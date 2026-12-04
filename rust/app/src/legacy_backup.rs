use crate::{
    issuer_icon::IssuerIcon,
    otp::{Account, Algorithm, Mode},
};
use aes::{
    Aes128,
    cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7},
};
use anyhow::{Context, Result, bail, ensure};
use data_encoding::{BASE64, HEXLOWER};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use zeroize::{Zeroize, Zeroizing};

const BEGIN: &str = "---BEGIN ENCRYPTED OTP TOKENS---";
const END: &str = "---END ENCRYPTED OTP TOKENS---";

#[derive(Serialize, Deserialize)]
struct Record {
    id: i32,
    index: i32,
    appear: i32,
    mode: String,
    issuer: String,
    account: String,
    secret: Zeroizing<String>,
    algorithm: String,
    period: u32,
    count: i32,
    digits: u32,
    icon: String,
}

pub fn recognizes(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|text| {
        text.trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with(BEGIN)
    })
}

pub fn decode(bytes: &[u8], passphrase: &str) -> Result<Vec<Account>> {
    let body = std::str::from_utf8(bytes)?
        .trim_start_matches('\u{feff}')
        .trim()
        .strip_prefix(BEGIN)
        .and_then(|text| text.strip_suffix(END))
        .context("The Certchip PEM header or footer is missing.")?;
    let encoded: Vec<u8> = body
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let mut plaintext = Zeroizing::new(
        BASE64
            .decode(&encoded)
            .context("Invalid Certchip PEM data.")?,
    );
    let key_iv = key_iv(passphrase)?;
    let (key, iv) = key_iv.as_bytes().split_at(16);
    let decrypted = cbc::Decryptor::<Aes128>::new_from_slices(key, iv)
        .map_err(|_| anyhow::anyhow!("Invalid Certchip encryption key."))?
        .decrypt_padded_mut::<Pkcs7>(&mut plaintext)
        .map_err(|_| anyhow::anyhow!("Incorrect passphrase or damaged Certchip backup."))?;
    let records: Vec<Record> = serde_json::from_slice(decrypted)
        .map_err(|_| anyhow::anyhow!("Incorrect passphrase or invalid Certchip account data."))?;

    // CardStore restores the order of the array written by GetJsonString.
    records
        .into_iter()
        .enumerate()
        .map(|(index, record)| {
            record
                .into_account()
                .with_context(|| format!("Invalid Certchip account at position {}.", index + 1))
        })
        .collect()
}

pub fn encode(accounts: &[Account], passphrase: &str) -> Result<String> {
    let records: Vec<Record> = accounts
        .iter()
        .enumerate()
        .map(|(index, account)| {
            account.validate()?;
            let index = i32::try_from(index)?;
            let (mode, period, count) = match account.mode {
                Mode::Totp { period } => ("totp", period, 0),
                Mode::Hotp { counter } => (
                    "hotp",
                    30,
                    i32::try_from(counter)
                        .context("A HOTP counter exceeds Certchip's supported range.")?,
                ),
            };
            Ok::<_, anyhow::Error>(Record {
                id: index,
                index,
                appear: 0,
                mode: mode.into(),
                issuer: account.issuer.clone(),
                account: account.name.clone(),
                secret: account.secret_base32(),
                algorithm: account.algorithm.label().into(),
                period,
                count,
                digits: account.digits,
                icon: account.icon.to_legacy()?.into_owned(),
            })
        })
        .collect::<Result<_>>()?;
    let json = Zeroizing::new(serde_json::to_string(&records)?);
    let mut ascii = Zeroizing::new(String::with_capacity(json.len() + 16));
    // Certchip's managed serializer sends ASCII JSON through the native ANSI boundary.
    for unit in json.encode_utf16() {
        if unit <= 0x7f {
            ascii.push(char::from(unit as u8));
        } else {
            write!(ascii, "\\u{unit:04x}")?;
        }
    }
    let length = ascii.len();
    let mut buffer = Zeroizing::new(ascii.as_bytes().to_vec());
    buffer.resize(length + 16, 0);
    let key_iv = key_iv(passphrase)?;
    let (key, iv) = key_iv.as_bytes().split_at(16);
    let encrypted = cbc::Encryptor::<Aes128>::new_from_slices(key, iv)
        .map_err(|_| anyhow::anyhow!("Invalid Certchip encryption key."))?
        .encrypt_padded_mut::<Pkcs7>(&mut buffer, length)
        .map_err(|_| anyhow::anyhow!("Could not encrypt the Certchip backup."))?;
    let encoded = BASE64.encode(encrypted);
    let mut pem = format!("{BEGIN}\n");
    for line in encoded.as_bytes().chunks(72) {
        pem.push_str(std::str::from_utf8(line)?);
        pem.push('\n');
    }
    pem.push_str(END);
    Ok(pem)
}

impl Record {
    fn into_account(self) -> Result<Account> {
        let mode = match self.mode.as_str() {
            "totp" => Mode::Totp {
                period: self.period,
            },
            "hotp" => Mode::Hotp {
                counter: u64::try_from(self.count).context("Negative HOTP counter.")?,
            },
            _ => bail!("Unknown Certchip account mode."),
        };
        let mut account = Account::new(
            &self.issuer,
            &self.account,
            &self.secret,
            Algorithm::parse(&self.algorithm)?,
            self.digits,
            mode,
        )?;
        account.icon = IssuerIcon::from_legacy(self.icon);
        Ok(account)
    }
}

fn key_iv(passphrase: &str) -> Result<Zeroizing<String>> {
    ensure!(
        !passphrase.is_empty() && !passphrase.contains('\0') && passphrase.len() <= 1024,
        "Enter the Certchip backup passphrase."
    );
    // PasswordForm hashes the UTF-8 passphrase before calling OTPKEY_SetCryptoKey,
    // which independently hashes the ASCII digest to produce the key and IV.
    let mut managed_digest = Md5::digest(passphrase.as_bytes());
    let managed_hex = Zeroizing::new(HEXLOWER.encode(&managed_digest));
    managed_digest.as_mut_slice().zeroize();
    let mut native_digest = Md5::digest(managed_hex.as_bytes());
    let key_iv = Zeroizing::new(HEXLOWER.encode(&native_digest));
    native_digest.as_mut_slice().zeroize();
    Ok(key_iv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_fixtures_decrypt_and_reencrypt_identically() {
        let fixtures = [
            (
                include_bytes!("../../../verification/legacy/rust/app-cases/encode-totp.stdout")
                    .as_slice(),
                1,
                "public-interop-example",
            ),
            (
                include_bytes!("../../../verification/legacy/rust/app-cases/encode-hotp.stdout")
                    .as_slice(),
                1,
                "public-interop-example",
            ),
            (
                include_bytes!("../../../verification/legacy/rust/app-cases/encode-unicode.stdout")
                    .as_slice(),
                2,
                "Café 🔐 مرحبا",
            ),
            (
                include_bytes!("../../../verification/legacy/rust/app-cases/encode-empty.stdout")
                    .as_slice(),
                0,
                "public-interop-example",
            ),
        ];
        for (pem, count, password) in fixtures {
            let accounts = decode(pem, password).unwrap();
            assert_eq!(accounts.len(), count);
            let expected = std::str::from_utf8(pem).unwrap().replace("\r\n", "\n");
            assert_eq!(encode(&accounts, password).unwrap(), expected.trim_end());
            assert!(decode(pem, "wrong example password").is_err());
        }
        let mut malformed = fixtures[0].0.to_vec();
        malformed.truncate(malformed.len() - 10);
        assert!(decode(&malformed, "public-interop-example").is_err());
    }
}
