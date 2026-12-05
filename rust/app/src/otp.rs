use crate::issuer_icon::IssuerIcon;
use anyhow::{Context, Result, anyhow, bail, ensure};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use std::time::{SystemTime, UNIX_EPOCH};
use url::{Url, form_urlencoded};
use uuid::Uuid;
use zeroize::{ZeroizeOnDrop, Zeroizing};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    pub fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_uppercase().as_str() {
            "SHA1" => Ok(Self::Sha1),
            "SHA256" => Ok(Self::Sha256),
            "SHA512" => Ok(Self::Sha512),
            _ => bail!("Choose SHA1, SHA256 or SHA512."),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA1",
            Self::Sha256 => "SHA256",
            Self::Sha512 => "SHA512",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Totp { period: u32 },
    Hotp { counter: u64 },
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Totp { .. } => "TOTP",
            Self::Hotp { .. } => "HOTP",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct Account {
    #[zeroize(skip)]
    pub id: Uuid,
    pub issuer: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[zeroize(skip)]
    pub algorithm: Algorithm,
    #[zeroize(skip)]
    pub digits: u32,
    #[zeroize(skip)]
    pub mode: Mode,
    #[zeroize(skip)]
    #[serde(default, skip_serializing_if = "IssuerIcon::is_initials")]
    pub icon: IssuerIcon,
    secret: Vec<u8>,
}

impl Account {
    pub fn new(
        issuer: &str,
        name: &str,
        secret: &str,
        algorithm: Algorithm,
        digits: u32,
        mode: Mode,
    ) -> Result<Self> {
        let cleaned = Zeroizing::new(
            secret
                .trim()
                .trim_end_matches('=')
                .chars()
                .filter(|ch| !ch.is_ascii_whitespace())
                .map(|ch| ch.to_ascii_uppercase())
                .collect::<String>(),
        );
        let secret = BASE32_NOPAD
            .decode(cleaned.as_bytes())
            .context("Enter a valid Base32 setup key.")?;
        let account = Self {
            id: Uuid::new_v4(),
            issuer: issuer.trim().to_owned(),
            name: name.trim().to_owned(),
            display_name: None,
            algorithm,
            digits,
            mode,
            icon: IssuerIcon::default(),
            secret,
        };
        account.validate()?;
        Ok(account)
    }

    pub fn validate(&self) -> Result<()> {
        let valid_label = |text: &str| text.len() <= 512 && !text.chars().any(char::is_control);
        ensure!(
            !self.name.is_empty()
                && valid_label(&self.name)
                && valid_label(&self.issuer)
                && self
                    .display_name
                    .as_deref()
                    .is_none_or(|name| !name.is_empty() && valid_label(name)),
            "Enter an account name and use up to 512 bytes per label."
        );
        ensure!(
            !self.secret.is_empty() && self.secret.len() <= 1024,
            "Enter a valid Base32 setup key."
        );
        ensure!(matches!(self.digits, 6 | 8), "Choose 6 or 8 digits.");
        if let Mode::Totp { period } = self.mode {
            ensure!(
                (1..=3600).contains(&period),
                "Enter a period from 1 to 3600 seconds."
            );
        }
        Ok(())
    }

    pub fn title(&self) -> &str {
        self.display_name.as_deref().unwrap_or_else(|| {
            if self.issuer.is_empty() {
                &self.name
            } else {
                &self.issuer
            }
        })
    }

    pub fn matches_legacy_record(&self, other: &Self) -> bool {
        self.issuer == other.issuer
            && self.name == other.name
            && self.secret == other.secret
            && self.algorithm == other.algorithm
            && self.digits == other.digits
            && match (self.mode, other.mode) {
                (Mode::Totp { period: a }, Mode::Totp { period: b }) => a == b,
                (Mode::Hotp { .. }, Mode::Hotp { .. }) => true,
                _ => false,
            }
    }

    pub fn from_uri(value: &str) -> Result<Self> {
        ensure!(value.len() <= 8192, "The setup link is too long.");
        let uri =
            Url::parse(value.trim()).map_err(|_| anyhow!("Enter a valid otpauth setup link."))?;
        ensure!(
            uri.scheme() == "otpauth"
                && uri.username().is_empty()
                && uri.password().is_none()
                && uri.port().is_none()
                && uri.fragment().is_none(),
            "Enter a valid otpauth setup link."
        );
        let label = percent_decode_str(uri.path().trim_start_matches('/'))
            .decode_utf8()
            .context("Invalid account label.")?;
        let (label_issuer, name) = label.split_once(':').unwrap_or(("", &label));
        let mut fields = std::collections::HashMap::new();
        for (key, value) in uri.query_pairs() {
            if matches!(
                key.as_ref(),
                "secret" | "issuer" | "algorithm" | "digits" | "counter" | "period" | "options"
            ) {
                ensure!(
                    fields
                        .insert(key.into_owned(), Zeroizing::new(value.into_owned()))
                        .is_none(),
                    "The setup link contains duplicate fields."
                );
            }
        }
        let field = |key: &str| fields.get(key).map(|v| v.as_str());
        let mode = match uri.host_str() {
            Some("totp") => Mode::Totp {
                period: field("period")
                    .unwrap_or("30")
                    .parse()
                    .context("Invalid period.")?,
            },
            Some("hotp") => Mode::Hotp {
                counter: field("counter")
                    .context("The setup link needs an initial counter.")?
                    .parse()
                    .context("Invalid counter.")?,
            },
            _ => bail!("The setup link must specify TOTP or HOTP."),
        };
        let mut account = Self::new(
            field("issuer")
                .filter(|text| !text.is_empty())
                .unwrap_or(label_issuer),
            name,
            field("secret").context("The setup link has no setup key.")?,
            Algorithm::parse(field("algorithm").unwrap_or("SHA1"))?,
            field("digits")
                .unwrap_or("6")
                .parse()
                .context("Invalid digit count.")?,
            mode,
        )?;
        if let Some(options) = field("options") {
            account.icon = IssuerIcon::from_legacy_qr_options(options);
        }
        Ok(account)
    }

    pub fn code_at(&self, seconds: u64) -> String {
        let factor = match self.mode {
            Mode::Totp { period } => seconds / u64::from(period),
            Mode::Hotp { counter } => counter,
        };
        hotp(&self.secret, self.algorithm, self.digits, factor)
    }

    pub fn secret_base32(&self) -> Zeroizing<String> {
        Zeroizing::new(BASE32_NOPAD.encode(&self.secret))
    }

    pub fn uri(&self) -> Result<Zeroizing<String>> {
        let mut uri = Url::parse(&format!(
            "otpauth://{}",
            self.mode.label().to_ascii_lowercase()
        ))?;
        let escaped = |label: &str| {
            form_urlencoded::byte_serialize(label.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        };
        let label = if self.issuer.is_empty() {
            escaped(&self.name)
        } else {
            format!("{}:{}", escaped(&self.issuer), escaped(&self.name))
        };
        uri.set_path(&label);
        {
            let mut query = uri.query_pairs_mut();
            query.append_pair("secret", &self.secret_base32());
            if !self.issuer.is_empty() {
                query.append_pair("issuer", &self.issuer);
            }
            query.append_pair("algorithm", self.algorithm.label());
            query.append_pair("digits", &self.digits.to_string());
            match self.mode {
                Mode::Hotp { counter } => query.append_pair("counter", &counter.to_string()),
                Mode::Totp { period } => query.append_pair("period", &period.to_string()),
            };
        }
        Ok(Zeroizing::new(uri.into()))
    }
}

pub fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn hotp(secret: &[u8], algorithm: Algorithm, digits: u32, counter: u64) -> String {
    let message = counter.to_be_bytes();
    macro_rules! calculate {
        ($hash:ty) => {{
            // HMAC accepts keys of any length.
            let mut mac = Hmac::<$hash>::new_from_slice(secret).expect("HMAC key");
            mac.update(&message);
            truncate(&mac.finalize().into_bytes())
        }};
    }
    let binary = match algorithm {
        Algorithm::Sha1 => calculate!(Sha1),
        Algorithm::Sha256 => calculate!(Sha256),
        Algorithm::Sha512 => calculate!(Sha512),
    };
    let value = binary % 10_u32.pow(digits);
    format!("{value:0width$}", width = digits as usize)
}

fn truncate(digest: &[u8]) -> u32 {
    let offset = usize::from(digest[digest.len() - 1] & 0x0f);
    u32::from_be_bytes([
        digest[offset] & 0x7f,
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4226_counters() {
        let codes = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, expected) in codes.into_iter().enumerate() {
            assert_eq!(
                hotp(b"12345678901234567890", Algorithm::Sha1, 6, counter as u64),
                expected
            );
        }
    }

    #[test]
    fn rfc6238_algorithms_and_rollover() {
        let cases = [
            (
                Algorithm::Sha1,
                b"12345678901234567890".as_slice(),
                [
                    "94287082", "07081804", "14050471", "89005924", "69279037", "65353130",
                ],
            ),
            (
                Algorithm::Sha256,
                b"12345678901234567890123456789012".as_slice(),
                [
                    "46119246", "68084774", "67062674", "91819424", "90698825", "77737706",
                ],
            ),
            (
                Algorithm::Sha512,
                b"1234567890123456789012345678901234567890123456789012345678901234".as_slice(),
                [
                    "90693936", "25091201", "99943326", "93441116", "38618901", "47863826",
                ],
            ),
        ];
        for (algorithm, secret, expected) in cases {
            let account = Account::new(
                "Example",
                "Test",
                &BASE32_NOPAD.encode(secret),
                algorithm,
                8,
                Mode::Totp { period: 30 },
            )
            .unwrap();
            for (time, expected) in [
                59,
                1111111109,
                1111111111,
                1234567890,
                2000000000,
                20000000000,
            ]
            .into_iter()
            .zip(expected)
            {
                assert_eq!(account.code_at(time), expected);
            }
            assert_ne!(account.code_at(59), account.code_at(60));
        }
    }

    #[test]
    fn imports_provisioning_links() {
        let key = "GEZD GNBV GY3T QOJQ GEZD GNBV GY3T QOJQ";
        let manual = Account::new(
            "Example",
            "alice",
            key,
            Algorithm::Sha1,
            6,
            Mode::Hotp { counter: 0 },
        )
        .unwrap();
        let uri = Account::from_uri("otpauth://hotp/Example%3Aalice%2Bwork?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0").unwrap();
        assert_eq!(uri.issuer, "Example");
        assert_eq!(uri.name, "alice+work");
        assert_eq!(uri.code_at(0), manual.code_at(0));
        assert!(Account::from_uri("otpauth://totp/x?secret=MY&secret=MY").is_err());
        assert!(Account::from_uri("otpauth://totp/x?secret=MY&period=0").is_err());
        assert!(Account::from_uri("https://example.test/").is_err());
    }
}
