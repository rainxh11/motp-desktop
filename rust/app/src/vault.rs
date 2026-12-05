use crate::otp::Account;
use anyhow::{Context, Result, anyhow, ensure};
use argon2::Argon2;
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, OsRng, Payload, rand_core::RngCore},
};
use motp::{legacy_backup, twofas_backup};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const MAX_FILE: usize = 8 * 1024 * 1024;
const VAULT_HEADER: &[u8] = b"mOTP-vault-1\0";
const PASSWORD_HEADER: &[u8] = b"mOTP-locked-1\0";
const BACKUP_HEADER: &[u8] = b"mOTP-backup-1\0";
const KEYED_HEADER: &[u8] = b"mOTP-keyed-2\0";
const PASSPHRASE_SLOT: &[u8] = b"mOTP-passphrase-slot-2\0";
const WINDOWS_SLOT: &[u8] = b"mOTP-windows-slot-2\0";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub appearance: Appearance,
    pub hide_codes: bool,
    pub auto_lock: bool,
    pub auto_hide: bool,
    pub always_on_top: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_feed: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub accounts: Vec<Account>,
    pub preferences: Preferences,
}

impl Data {
    fn validate(&self) -> Result<()> {
        let mut ids = HashSet::new();
        for account in &self.accounts {
            account.validate()?;
            ensure!(ids.insert(account.id), "Duplicate account IDs in storage.");
        }
        Ok(())
    }
}

pub struct Vault {
    path: PathBuf,
    _instance: File,
}

pub enum Opened {
    Ready(Data, Access),
    Locked { windows: bool },
}

#[derive(Default)]
pub struct Access(AccessKind);

#[derive(Default)]
enum AccessKind {
    #[default]
    Unlocked,
    Passphrase(Zeroizing<String>),
    Keyed {
        key: Zeroizing<[u8; 32]>,
        passphrase_slot: Vec<u8>,
        windows_slot: Vec<u8>,
    },
}

impl Access {
    pub fn passphrase(value: Zeroizing<String>) -> Self {
        Self(AccessKind::Passphrase(value))
    }

    pub fn locked_on_startup(&self) -> bool {
        !matches!(self.0, AccessKind::Unlocked)
    }

    pub fn has_windows(&self) -> bool {
        matches!(self.0, AccessKind::Keyed { .. })
    }
}

enum Unlock<'a> {
    Passphrase(&'a str),
    Windows(&'a str),
}

impl Vault {
    pub fn open() -> Result<Self> {
        let local =
            std::env::var_os("LOCALAPPDATA").context("Windows local app data is unavailable.")?;
        Self::open_at(&PathBuf::from(local).join("mOTP"))
    }

    pub fn storage_location(&self) -> &Path {
        if self.path.exists() {
            &self.path
        } else {
            self.path.parent().unwrap_or(&self.path)
        }
    }

    #[cfg(windows)]
    pub(crate) fn window_placement_path(&self) -> PathBuf {
        self.path.with_file_name("window.json")
    }

    pub(crate) fn open_at(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let instance = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("vault.lock"))?;
        instance
            .try_lock()
            .context("Another mOTP window already owns this vault.")?;
        Ok(Self {
            path: dir.join("vault.bin"),
            _instance: instance,
        })
    }

    pub fn read(&self, passphrase: Option<&str>) -> Result<Opened> {
        self.read_using(passphrase.map(Unlock::Passphrase))
    }

    #[cfg(windows)]
    pub fn read_with_windows(
        &self,
        password: &crate::windows_account::VerifiedPassword,
    ) -> Result<Opened> {
        self.read_using(Some(Unlock::Windows(password.as_str())))
    }

    fn read_using(&self, unlock: Option<Unlock<'_>>) -> Result<Opened> {
        let bytes = match read_bounded(&self.path) {
            Ok(bytes) => bytes,
            Err(err)
                if err
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
            {
                ensure!(unlock.is_none(), "The protected vault file is unavailable.");
                return Ok(Opened::Ready(Data::default(), Access::default()));
            }
            Err(err) => return Err(err),
        };
        let bytes = bytes
            .strip_prefix(VAULT_HEADER)
            .context("Unrecognized mOTP vault.")?;
        let bytes = dpapi(bytes, false).context("Windows could not open this mOTP vault.")?;
        let (data, access) = if let Some(payload) = bytes.strip_prefix(KEYED_HEADER) {
            let mut reader = payload;
            let passphrase_slot = take_slot(&mut reader, PASSPHRASE_SLOT)?;
            let windows_slot = take_slot(&mut reader, WINDOWS_SLOT)?;
            ensure!(reader.len() >= 40, "Damaged protected vault.");
            let Some(unlock) = unlock else {
                return Ok(Opened::Locked { windows: true });
            };
            let candidate = match unlock {
                Unlock::Passphrase(passphrase) => {
                    decrypt(PASSPHRASE_SLOT, passphrase_slot, passphrase)?
                }
                Unlock::Windows(password) => decrypt(WINDOWS_SLOT, windows_slot, password)
                    .context("Use your vault passphrase if your Windows password has changed.")?,
            };
            let mut key = Zeroizing::new([0_u8; 32]);
            ensure!(candidate.len() == key.len(), "Damaged vault key.");
            key.copy_from_slice(&candidate);
            let (nonce, encrypted) = reader.split_at(24);
            let decrypted = Zeroizing::new(
                XChaCha20Poly1305::new((&*key).into())
                    .decrypt(
                        XNonce::from_slice(nonce),
                        Payload {
                            msg: encrypted,
                            aad: KEYED_HEADER,
                        },
                    )
                    .map_err(|_| anyhow!("Could not decrypt the protected vault data."))?,
            );
            (
                serde_json::from_slice(&decrypted)?,
                Access(AccessKind::Keyed {
                    key,
                    passphrase_slot: passphrase_slot.to_vec(),
                    windows_slot: windows_slot.to_vec(),
                }),
            )
        } else if bytes.starts_with(PASSWORD_HEADER) {
            let Some(Unlock::Passphrase(passphrase)) = unlock else {
                return Ok(Opened::Locked { windows: false });
            };
            let plaintext = decrypt(PASSWORD_HEADER, &bytes, passphrase)?;
            (
                serde_json::from_slice(&plaintext)?,
                Access::passphrase(Zeroizing::new(passphrase.to_owned())),
            )
        } else {
            ensure!(unlock.is_none(), "This vault does not have a passphrase.");
            (serde_json::from_slice(&bytes)?, Access::default())
        };
        let data: Data = data;
        data.validate()?;
        Ok(Opened::Ready(data, access))
    }

    #[cfg(windows)]
    pub fn set_windows_access(
        &self,
        data: &Data,
        enable: bool,
        passphrase: &str,
        account: &crate::windows_account::VerifiedPassword,
    ) -> Result<Access> {
        self.update_windows_access(data, enable, passphrase, account.as_str())
    }

    #[cfg(windows)]
    pub fn reset(&self, _account: &crate::windows_account::VerifiedPassword) -> Result<Data> {
        self.reset_contents()
    }

    #[cfg(windows)]
    fn reset_contents(&self) -> Result<Data> {
        let data = Data::default();
        self.write(&data, &Access::default())?;
        Ok(data)
    }

    fn update_windows_access(
        &self,
        data: &Data,
        enable: bool,
        passphrase: &str,
        windows_password: &str,
    ) -> Result<Access> {
        let opened = self.read(Some(passphrase))?;
        ensure!(
            matches!(opened, Opened::Ready(_, ref access) if access.locked_on_startup()),
            "Set a vault passphrase first."
        );
        let access = if enable {
            let mut key = Zeroizing::new([0_u8; 32]);
            OsRng.fill_bytes(key.as_mut());
            let passphrase_slot = encrypt(PASSPHRASE_SLOT, key.as_ref(), passphrase)?;
            let windows_slot = encrypt(WINDOWS_SLOT, key.as_ref(), windows_password)?;
            Access(AccessKind::Keyed {
                key,
                passphrase_slot,
                windows_slot,
            })
        } else {
            Access::passphrase(Zeroizing::new(passphrase.to_owned()))
        };
        self.write(data, &access)?;
        Ok(access)
    }

    pub fn write(&self, data: &Data, access: &Access) -> Result<()> {
        data.validate()?;
        let plaintext = Zeroizing::new(serde_json::to_vec(data)?);
        let payload = match &access.0 {
            AccessKind::Unlocked => plaintext,
            AccessKind::Passphrase(passphrase) => {
                Zeroizing::new(encrypt(PASSWORD_HEADER, &plaintext, passphrase)?)
            }
            AccessKind::Keyed {
                key,
                passphrase_slot,
                windows_slot,
            } => {
                let mut nonce = [0; 24];
                OsRng.fill_bytes(&mut nonce);
                let encrypted = XChaCha20Poly1305::new((&**key).into())
                    .encrypt(
                        XNonce::from_slice(&nonce),
                        Payload {
                            msg: &plaintext,
                            aad: KEYED_HEADER,
                        },
                    )
                    .map_err(|_| anyhow!("Could not encrypt the protected vault data."))?;
                let mut body = KEYED_HEADER.to_vec();
                body.extend_from_slice(passphrase_slot);
                body.extend_from_slice(windows_slot);
                body.extend_from_slice(&nonce);
                body.extend_from_slice(&encrypted);
                Zeroizing::new(body)
            }
        };
        let encrypted = dpapi(&payload, true).context("Windows could not protect the vault.")?;
        let mut contents = VAULT_HEADER.to_vec();
        contents.extend_from_slice(&encrypted);
        atomic_write(&self.path, &contents)
    }
}

fn take_slot<'a>(body: &mut &'a [u8], header: &[u8]) -> Result<&'a [u8]> {
    // A slot is the header, Argon2 salt, XChaCha nonce, wrapped 32-byte key, and AEAD tag.
    let size = header.len() + 16 + 24 + 32 + 16;
    let (slot, remaining) = body
        .split_at_checked(size)
        .context("Damaged vault key slot.")?;
    ensure!(slot.starts_with(header), "Damaged vault key slot.");
    *body = remaining;
    Ok(slot)
}

pub fn export_backup(path: &Path, data: &Data, passphrase: &str) -> Result<()> {
    let plaintext = Zeroizing::new(serde_json::to_vec(&data.accounts)?);
    atomic_write(path, &encrypt(BACKUP_HEADER, &plaintext, passphrase)?)
}

pub fn export_legacy_backup(path: &Path, data: &Data, passphrase: &str) -> Result<()> {
    atomic_write(
        path,
        legacy_backup::encode(&data.accounts, passphrase)?.as_bytes(),
    )
}

pub fn export_twofas_backup(path: &Path, data: &Data, password: Option<&str>) -> Result<()> {
    atomic_write(path, &twofas_backup::encode(&data.accounts, password)?)
}

pub struct RestoredBackup {
    accounts: Vec<Account>,
    match_records: bool,
}

impl RestoredBackup {
    pub fn merge_into(self, data: &mut Data) {
        let mut matched = if self.match_records {
            vec![false; data.accounts.len()]
        } else {
            Vec::new()
        };
        let mut ids: HashSet<_> = data.accounts.iter().map(|account| account.id).collect();
        for account in self.accounts {
            let existing = matched
                .iter_mut()
                .zip(&data.accounts)
                .find(|(used, current)| !**used && current.matches_legacy_record(&account));
            if let Some((used, _)) = existing {
                *used = true;
            } else if ids.insert(account.id) {
                data.accounts.push(account);
            }
        }
    }
}

pub fn import_backup(path: &Path, passphrase: &str) -> Result<RestoredBackup> {
    let bytes = Zeroizing::new(read_bounded(path)?);
    if legacy_backup::recognizes(&bytes) {
        return Ok(RestoredBackup {
            accounts: legacy_backup::decode(&bytes, passphrase)?,
            match_records: true,
        });
    }
    let json_start = bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(&bytes)
        .iter()
        .find(|byte| !byte.is_ascii_whitespace());
    if !bytes.starts_with(BACKUP_HEADER)
        && (json_start == Some(&b'{')
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("2fas")))
    {
        return Ok(RestoredBackup {
            accounts: twofas_backup::decode(&bytes, passphrase)?,
            match_records: true,
        });
    }
    let plaintext = decrypt(BACKUP_HEADER, &bytes, passphrase)?;
    let accounts: Vec<Account> = serde_json::from_slice(&plaintext)?;
    for account in &accounts {
        account.validate()?;
    }
    Ok(RestoredBackup {
        accounts,
        match_records: false,
    })
}

pub fn validate_passphrase(passphrase: &str) -> Result<()> {
    ensure!(
        passphrase.chars().count() >= 8 && passphrase.len() <= 1024,
        "Use a passphrase of at least 8 characters and at most 1024 bytes."
    );
    Ok(())
}

fn cipher(passphrase: &str, salt: &[u8]) -> Result<XChaCha20Poly1305> {
    let mut key = Zeroizing::new([0_u8; 32]);
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut())
        .map_err(|_| anyhow!("Could not derive the encryption key."))?;
    Ok(XChaCha20Poly1305::new((&*key).into()))
}

fn encrypt(header: &[u8], plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    let mut salt = [0; 16];
    let mut nonce = [0; 24];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = cipher(passphrase, &salt)?
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: header,
            },
        )
        .map_err(|_| anyhow!("Could not encrypt the data."))?;
    let mut output = header.to_vec();
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend(ciphertext);
    Ok(output)
}

fn decrypt(header: &[u8], bytes: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>> {
    let payload = bytes
        .strip_prefix(header)
        .filter(|payload| payload.len() >= 56)
        .context("Unrecognized or incomplete encrypted file.")?;
    let (salt, rest) = payload.split_at(16);
    let (nonce, ciphertext) = rest.split_at(24);
    let decoded = cipher(passphrase, salt)?
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: header,
            },
        )
        .map_err(|_| anyhow!("Incorrect passphrase or damaged encrypted data."))?;
    Ok(Zeroizing::new(decoded))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_FILE, "The file exceeds the 8 MB limit.");
    Ok(bytes)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= MAX_FILE, "The file exceeds the 8 MB limit.");
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).context("Could not save the file.")?;
    Ok(())
}

#[cfg(windows)]
fn dpapi(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: Both blobs describe live buffers. DPAPI owns the output allocation until LocalFree.
    unsafe {
        let success = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if success == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if output.cbData == 0 {
            LocalFree(output.pbData.cast());
            return Ok(Zeroizing::new(Vec::new()));
        }
        let native = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = Zeroizing::new(native.to_vec());
        zeroize::Zeroize::zeroize(native);
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> {
    anyhow::bail!("mOTP's local vault requires Windows.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otp::{Algorithm, Mode};
    use motp::issuer_icon::{IssuerIcon, IssuerImage};

    fn data() -> Data {
        let account = Account::new(
            "Example",
            "Testing",
            "GEZDGNBVGY3TQOJQ",
            Algorithm::Sha1,
            6,
            Mode::Hotp { counter: 4 },
        )
        .unwrap();
        Data {
            accounts: vec![account],
            ..Data::default()
        }
    }

    #[test]
    fn encrypted_backup_rejects_wrong_password_and_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.motp");
        export_backup(&path, &data(), "example passphrase").unwrap();
        assert!(import_backup(&path, "wrong passphrase").is_err());
        assert_eq!(
            import_backup(&path, "example passphrase").unwrap().accounts[0]
                .mode
                .label(),
            "HOTP"
        );
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(import_backup(&path, "example passphrase").is_err());
    }

    #[test]
    fn legacy_restore_preserves_existing_hotp_counter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.pem");
        export_legacy_backup(&path, &data(), "public test passphrase").unwrap();
        let mut destination = data();
        destination.accounts[0].mode = Mode::Hotp { counter: 9 };
        import_backup(&path, "public test passphrase")
            .unwrap()
            .merge_into(&mut destination);
        assert_eq!(destination.accounts.len(), 1);
        assert!(destination.accounts[0].mode == Mode::Hotp { counter: 9 });
        assert!(import_backup(&path, "wrong passphrase").is_err());
        let mut empty = Data::default();
        import_backup(&path, "public test passphrase")
            .unwrap()
            .merge_into(&mut empty);
        assert!(empty.accounts[0].mode == Mode::Hotp { counter: 4 });
    }

    #[test]
    fn duplicate_legacy_rows_survive_a_first_restore_without_reappearing_on_repeat() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.pem");
        let mut source = data();
        let mut second = source.accounts[0].clone();
        second.id = uuid::Uuid::new_v4();
        second.mode = Mode::Hotp { counter: 8 };
        source.accounts.push(second);
        export_legacy_backup(&path, &source, "public test passphrase").unwrap();
        let mut destination = Data::default();
        for _ in 0..2 {
            import_backup(&path, "public test passphrase")
                .unwrap()
                .merge_into(&mut destination);
            assert_eq!(destination.accounts.len(), 2);
            assert!(destination.accounts[0].mode == Mode::Hotp { counter: 4 });
            assert!(destination.accounts[1].mode == Mode::Hotp { counter: 8 });
        }
    }

    #[test]
    fn twofas_files_round_trip_and_preserve_existing_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = data();
        source.accounts[0].display_name = Some("Work account".into());
        source.accounts.push(
            Account::new(
                "Example",
                "Time based",
                "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
                Algorithm::Sha256,
                8,
                Mode::Totp { period: 45 },
            )
            .unwrap(),
        );
        for password in [None, Some("short")] {
            // Restore also detects a 2FAS file by its contents if renamed.
            let file = dir.path().join("backup.json");
            export_twofas_backup(&file, &source, password).unwrap();
            let mut destination = data();
            destination.accounts[0].mode = Mode::Hotp { counter: 19 };

            if password.is_some() {
                assert!(import_backup(&file, "").is_err());
                assert!(import_backup(&file, "wrong").is_err());
            }
            let restored = import_backup(&file, password.unwrap_or_default()).unwrap();
            for (expected, actual) in source.accounts.iter().zip(&restored.accounts) {
                assert!(expected.matches_legacy_record(actual));
                assert!(expected.mode == actual.mode);
                assert_eq!(expected.title(), actual.title());
            }
            assert_eq!(restored.accounts.len(), source.accounts.len());
            restored.merge_into(&mut destination);
            import_backup(&file, password.unwrap_or_default())
                .unwrap()
                .merge_into(&mut destination);
            assert_eq!(destination.accounts.len(), 2);
            assert!(destination.accounts[0].mode == Mode::Hotp { counter: 19 });
            if let Some(password) = password {
                let mut contents: serde_json::Value =
                    serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
                assert_eq!(contents["services"].as_array().unwrap().len(), 0);
                let mut payload = contents["servicesEncrypted"].as_str().unwrap().to_owned();
                let replacement = if payload.starts_with('A') { "B" } else { "A" };
                payload.replace_range(..1, replacement);
                contents["servicesEncrypted"] = payload.into();
                fs::write(&file, serde_json::to_vec(&contents).unwrap()).unwrap();
                assert!(import_backup(&file, password).is_err());
            }
        }
    }

    #[test]
    #[ignore = "requires the private 2fas-backup samples and MOTP_TWO_FAS_FIXTURE_PASSWORD"]
    fn twofas_android_samples_round_trip() {
        let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../2fas-backup");
        let password = Zeroizing::new(std::env::var("MOTP_TWO_FAS_FIXTURE_PASSWORD").unwrap());
        let (mut plain, mut encrypted) = (None, None);
        for entry in fs::read_dir(fixture_dir).unwrap() {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("2fas"))
            {
                if let Ok(backup) = import_backup(&path, "") {
                    assert!(plain.replace(backup).is_none());
                } else {
                    assert!(import_backup(&path, "incorrect test password").is_err());
                    let backup = import_backup(&path, &password).unwrap();
                    assert!(encrypted.replace(backup).is_none());
                }
            }
        }
        let plain = plain.unwrap();
        let encrypted = encrypted.unwrap();
        let compare = |expected: &[Account], actual: &[Account]| {
            assert_eq!(expected.len(), 17);
            assert_eq!(expected.len(), actual.len());
            for (expected, actual) in expected.iter().zip(actual) {
                assert!(expected.matches_legacy_record(actual));
                assert!(expected.mode == actual.mode);
                assert!(expected.title() == actual.title());
                assert!(expected.code_at(1_800_000_000) == actual.code_at(1_800_000_000));
            }
        };
        compare(&plain.accounts, &encrypted.accounts);
        let mut source = Data::default();
        plain.merge_into(&mut source);
        encrypted.merge_into(&mut source);
        assert_eq!(source.accounts.len(), 17);
        let dir = tempfile::tempdir().unwrap();
        let exported_plain = dir.path().join("plain.2fas");
        let exported_encrypted = dir.path().join("protected.2fas");
        for (path, password) in [
            (&exported_plain, None),
            (&exported_encrypted, Some(password.as_str())),
        ] {
            export_twofas_backup(path, &source, password).unwrap();
            let restored = import_backup(path, password.unwrap_or_default()).unwrap();
            compare(&source.accounts, &restored.accounts);
        }
    }

    #[test]
    fn both_backup_formats_preserve_custom_issuer_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.jpg");
        image::RgbImage::from_pixel(64, 64, image::Rgb([28, 128, 220]))
            .save(&path)
            .unwrap();
        let icon = IssuerIcon::Image(IssuerImage::open(&path).unwrap());
        let mut source = data();
        source.accounts[0].icon = icon.clone();
        let backup = dir.path().join("accounts.motp");
        let pem = dir.path().join("accounts.pem");
        export_backup(&backup, &source, "example passphrase").unwrap();
        export_legacy_backup(&pem, &source, "example passphrase").unwrap();
        for file in [backup, pem] {
            let restored = import_backup(&file, "example passphrase").unwrap();
            assert_eq!(restored.accounts[0].icon, icon);
        }
    }

    #[cfg(windows)]
    #[test]
    fn vault_locks_instance_and_round_trips_dpapi() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open_at(dir.path()).unwrap();
        assert!(Vault::open_at(dir.path()).is_err());
        let access = Access::passphrase(Zeroizing::new("example passphrase".into()));
        vault.write(&data(), &access).unwrap();
        assert!(matches!(
            vault.read(None).unwrap(),
            Opened::Locked { windows: false }
        ));
        assert!(vault.read(Some("wrong passphrase")).is_err());
        let Opened::Ready(restored, _) = vault.read(Some("example passphrase")).unwrap() else {
            panic!()
        };
        assert_eq!(
            restored.accounts[0].code_at(0),
            data().accounts[0].code_at(0)
        );
    }

    #[cfg(windows)]
    #[test]
    fn enabling_and_disabling_windows_access_preserves_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open_at(dir.path()).unwrap();
        let passphrase = "example vault passphrase";
        let windows_password = "public test account password";
        let mut entries = data();
        let access = Access::passphrase(Zeroizing::new(passphrase.into()));
        vault.write(&entries, &access).unwrap();
        let before = fs::read(&vault.path).unwrap();
        assert!(
            vault
                .update_windows_access(&entries, true, "different passphrase", windows_password)
                .is_err()
        );
        assert_eq!(fs::read(&vault.path).unwrap(), before);
        let enabled = vault
            .update_windows_access(&entries, true, passphrase, windows_password)
            .unwrap();
        assert!(enabled.has_windows());
        assert!(matches!(
            vault.read(None).unwrap(),
            Opened::Locked { windows: true }
        ));
        assert!(
            vault
                .read_using(Some(Unlock::Windows("unrelated password")))
                .is_err()
        );
        let Opened::Ready(_, recovered) = vault
            .read_using(Some(Unlock::Windows(windows_password)))
            .unwrap()
        else {
            panic!("The Windows recovery slot should open the vault");
        };
        entries.accounts[0].mode = Mode::Hotp { counter: 23 };
        vault.write(&entries, &recovered).unwrap();
        let Opened::Ready(changed, _) = vault.read(Some(passphrase)).unwrap() else {
            panic!("The app passphrase should still open the vault");
        };
        assert!(changed.accounts[0].mode == Mode::Hotp { counter: 23 });
        vault
            .update_windows_access(&changed, false, passphrase, windows_password)
            .unwrap();
        assert!(matches!(
            vault
                .read_using(Some(Unlock::Windows(windows_password)))
                .unwrap(),
            Opened::Locked { windows: false }
        ));
        assert!(
            matches!(vault.read(Some(passphrase)).unwrap(), Opened::Ready(_, access) if !access.has_windows())
        );
    }

    #[cfg(windows)]
    #[test]
    fn reset_clears_an_isolated_vault_and_its_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open_at(dir.path()).unwrap();
        let access = Access::passphrase(Zeroizing::new("example app passphrase".into()));
        vault.write(&data(), &access).unwrap();
        let cleared = vault.reset_contents().unwrap();
        assert!(cleared.accounts.is_empty());
        assert!(
            matches!(vault.read(None).unwrap(), Opened::Ready(data, access)
            if data.accounts.is_empty() && !access.locked_on_startup())
        );
    }
}
