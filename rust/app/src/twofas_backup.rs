use crate::otp::{Account, Algorithm, Mode};
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, OsRng, rand_core::RngCore},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use data_encoding::BASE64;
use pbkdf2::pbkdf2_hmac;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const SCHEMA_VERSION: u32 = 4;
const SALT_LEN: usize = 256;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const ITERATIONS: u32 = 10_000;
const DEFAULT_ICON_COLLECTION: &str = "a5b3fb65-4ec5-43e6-8ec1-49e24ca9e7ad";

// The password-check marker is part of the 2FAS schema.
const REFERENCE: &[u8] = b"tRViSsLKzd86Hprh4ceC2OP7xazn4rrt4xhfEUbOjxLX8Rc3mkISXE0lWbmnWfggogbBJhtYgpK6fMl1D6mtsy92R3HkdGfwuXbzLebqVFJsR7IZ2w58t938iymwG4824igYy1wi6n2WDpO1Q1P69zwJGs2F5a1qP4MyIiDSD7NCV2OvidXQCBnDlGfmz0f1BQySRkkt4ryiJeCjD2o4QsveJ9uDBUn8ELyOrESv5R5DMDkD4iAF8TXU7KyoJujd";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportBackup {
    schema_version: u32,
    services: Option<Vec<Service>>,
    services_encrypted: Option<String>,
    reference: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportBackup {
    services: Vec<Service>,
    groups: [(); 0],
    updated_at: u64,
    schema_version: u32,
    app_version_code: u32,
    app_version_name: &'static str,
    app_origin: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    services_encrypted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    name: String,
    secret: Zeroizing<String>,
    #[serde(default)]
    updated_at: u64,
    otp: Otp,
    order: Order,
    #[serde(skip_deserializing)]
    icon: Option<Icon>,
}

#[derive(Deserialize, Serialize)]
struct Order {
    position: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Icon {
    selected: &'static str,
    icon_collection: IconCollection,
}

#[derive(Serialize)]
struct IconCollection {
    id: &'static str,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Otp {
    label: Option<String>,
    account: Option<String>,
    issuer: Option<String>,
    digits: Option<u32>,
    period: Option<u32>,
    algorithm: Option<String>,
    counter: Option<i32>,
    token_type: Option<String>,
    source: Option<String>,
}

pub fn decode(bytes: &[u8], password: &str) -> Result<Vec<Account>> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let backup: ImportBackup =
        serde_json::from_slice(bytes).map_err(|_| anyhow!("Invalid 2FAS backup file."))?;
    ensure!(
        (1..=SCHEMA_VERSION).contains(&backup.schema_version),
        "Unsupported 2FAS backup schema (version {}).",
        backup.schema_version
    );
    let mut services: Vec<Service> = match (backup.reference, backup.services_encrypted) {
        (Some(reference), Some(encrypted)) => {
            ensure!(
                backup.services.is_none_or(|services| services.is_empty()),
                "Invalid 2FAS backup. It contains both encrypted and plaintext accounts."
            );
            ensure!(
                !password.is_empty(),
                "Enter the password for this 2FAS backup."
            );
            ensure!(
                decrypt(&reference, password)?.as_slice() == REFERENCE,
                "Invalid 2FAS backup password reference."
            );
            let decrypted = decrypt(&encrypted, password)?;
            serde_json::from_slice(&decrypted)
                .map_err(|_| anyhow!("Invalid account data in the 2FAS backup."))?
        }
        (None, None) => backup
            .services
            .context("The 2FAS backup has no account list.")?,
        _ => bail!("The encrypted 2FAS backup is missing data."),
    };
    services.sort_by_key(|service| service.order.position);
    services
        .into_iter()
        .enumerate()
        .map(|(index, service)| {
            service
                .into_account()
                .map_err(|error| anyhow!("2FAS account {}: {error}", index + 1))
        })
        .collect()
}

pub fn encode(accounts: &[Account], password: Option<&str>) -> Result<Zeroizing<Vec<u8>>> {
    let updated_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    let mut backup = ExportBackup {
        services: accounts
            .iter()
            .enumerate()
            .map(|(position, account)| Service::from_account(account, position, updated_at))
            .collect::<Result<_>>()?,
        groups: [],
        updated_at,
        schema_version: SCHEMA_VERSION,
        app_version_code: 0,
        app_version_name: env!("CARGO_PKG_VERSION"),
        // This is the Android dialect. Other 2FAS readers may treat origin as an enum.
        app_origin: "android",
        services_encrypted: None,
        reference: None,
    };
    if let Some(password) = password {
        ensure!(
            !password.trim().is_empty(),
            "Enter a password for the encrypted 2FAS export."
        );
        let salt = random::<SALT_LEN>()?;
        let cipher = cipher(password, &salt);
        let services = Zeroizing::new(serde_json::to_vec(&backup.services)?);
        let reference_nonce = random::<NONCE_LEN>()?;
        let mut services_nonce = random::<NONCE_LEN>()?;
        while services_nonce == reference_nonce {
            services_nonce = random()?;
        }
        backup.reference = Some(encrypt(&cipher, &salt, &reference_nonce, REFERENCE)?);
        backup.services_encrypted = Some(encrypt(&cipher, &salt, &services_nonce, &services)?);
        backup.services.clear();
    }
    Ok(Zeroizing::new(serde_json::to_vec(&backup)?))
}

impl Service {
    fn into_account(self) -> Result<Account> {
        let otp = self.otp;
        let mode = match otp
            .token_type
            .as_deref()
            .unwrap_or("TOTP")
            .to_ascii_uppercase()
            .as_str()
        {
            "TOTP" => Mode::Totp {
                period: otp.period.unwrap_or(30),
            },
            "HOTP" => Mode::Hotp {
                counter: u64::try_from(otp.counter.unwrap_or(1))
                    .context("Invalid HOTP counter.")?,
            },
            "STEAM" => bail!("Steam codes are unsupported."),
            _ => bail!("Unsupported OTP type."),
        };
        let issuer = otp.issuer.as_deref().unwrap_or_default();
        let name = [otp.account.as_deref(), otp.label.as_deref()]
            .into_iter()
            .flatten()
            .find(|text| !text.trim().is_empty())
            .unwrap_or(&self.name);
        let algorithm = Algorithm::parse(otp.algorithm.as_deref().unwrap_or("SHA1"))
            .map_err(|_| anyhow!("Unsupported OTP algorithm."))?;
        let mut account = Account::new(
            issuer,
            name,
            &self.secret,
            algorithm,
            otp.digits.unwrap_or(6),
            mode,
        )?;
        let display_name = self.name.trim();
        if !display_name.is_empty() && display_name != account.title() {
            account.display_name = Some(display_name.to_owned());
            account.validate()?;
        }
        Ok(account)
    }

    fn from_account(account: &Account, position: usize, updated_at: u64) -> Result<Self> {
        account.validate()?;
        let (period, counter) = match account.mode {
            Mode::Totp { period } => (Some(period), None),
            Mode::Hotp { counter } => (
                None,
                Some(
                    i32::try_from(counter)
                        .context("An account's HOTP counter exceeds the 2FAS limit.")?,
                ),
            ),
        };
        Ok(Self {
            name: account.title().to_owned(),
            secret: account.secret_base32(),
            updated_at,
            otp: Otp {
                label: Some(account.name.clone()),
                account: Some(account.name.clone()),
                issuer: (!account.issuer.is_empty()).then(|| account.issuer.clone()),
                digits: Some(account.digits),
                period,
                algorithm: Some(account.algorithm.label().into()),
                counter,
                token_type: Some(account.mode.label().into()),
                source: Some("Manual".into()),
            },
            order: Order {
                position: i32::try_from(position)?,
            },
            icon: Some(Icon {
                selected: "IconCollection",
                icon_collection: IconCollection {
                    id: DEFAULT_ICON_COLLECTION,
                },
            }),
        })
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| anyhow!("Could not generate random backup data."))?;
    Ok(bytes)
}

fn cipher(password: &str, salt: &[u8]) -> Aes256Gcm {
    let mut key = Zeroizing::new([0; 32]);
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, ITERATIONS, key.as_mut());
    Aes256Gcm::new(key.as_ref().into())
}

// 2FAS stores base64(ciphertext || tag):base64(salt):base64(nonce).
fn decrypt(payload: &str, password: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut parts = payload.split(':');
    let mut next = || {
        parts
            .next()
            .and_then(|part| BASE64.decode(part.as_bytes()).ok())
            .context("Invalid encrypted 2FAS backup data.")
    };
    let (encrypted, salt, nonce) = (next()?, next()?, next()?);
    ensure!(
        parts.next().is_none()
            && encrypted.len() >= TAG_LEN
            && !salt.is_empty()
            && nonce.len() == NONCE_LEN,
        "Invalid encrypted 2FAS backup data."
    );
    cipher(password, &salt)
        .decrypt(Nonce::from_slice(&nonce), encrypted.as_slice())
        .map(Zeroizing::new)
        .map_err(|_| anyhow!("Incorrect 2FAS password or damaged encrypted data."))
}

fn encrypt(
    cipher: &Aes256Gcm,
    salt: &[u8],
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
) -> Result<String> {
    let encrypted = cipher
        .encrypt(Nonce::from_slice(nonce), plaintext)
        .map_err(|_| anyhow!("Could not encrypt the 2FAS backup."))?;
    Ok(format!(
        "{}:{}:{}",
        BASE64.encode(&encrypted),
        BASE64.encode(salt),
        BASE64.encode(nonce)
    ))
}
