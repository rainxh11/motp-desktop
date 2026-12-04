use anyhow::{Context, Result, bail};
use motp::{
    issuer_icon::{IssuerIcon, IssuerImage},
    legacy_backup,
    otp::{Account, Algorithm, Mode},
};
use serde::Deserialize;
use std::{collections::HashMap, io::Write};

#[derive(Deserialize)]
struct Fixture {
    mode: String,
    issuer: String,
    account: String,
    secret: String,
    algorithm: String,
    period: u32,
    count: u64,
    digits: u32,
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let case = args.next().context("Select a public backup fixture.")?;
    let fixtures: HashMap<String, Vec<Fixture>> =
        serde_json::from_str(include_str!("../../../verification/legacy/cases.json"))?;
    let mut accounts = fixtures
        .get(&case)
        .context("Unknown backup fixture.")?
        .iter()
        .map(|fixture| {
            let mode = match fixture.mode.as_str() {
                "hotp" => Mode::Hotp {
                    counter: fixture.count,
                },
                "totp" => Mode::Totp {
                    period: fixture.period,
                },
                _ => bail!("Unknown fixture mode."),
            };
            Account::new(
                &fixture.issuer,
                &fixture.account,
                &fixture.secret,
                Algorithm::parse(&fixture.algorithm)?,
                fixture.digits,
                mode,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(image) = args.next() {
        let first = accounts
            .first_mut()
            .context("Choose a nonempty backup fixture.")?;
        first.icon = IssuerIcon::Image(IssuerImage::open(std::path::Path::new(&image))?);
    }
    let password = if case == "unicode" {
        "Café 🔐 مرحبا"
    } else {
        "public-interop-example"
    };
    let pem = legacy_backup::encode(&accounts, password)?;
    std::io::stdout().lock().write_all(pem.as_bytes())?;
    Ok(())
}
