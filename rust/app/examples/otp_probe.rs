use anyhow::{Result, anyhow, bail};
use motp::otp::{Account, Algorithm, Mode};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [kind, algorithm, digits, period, factor] = args.as_slice() else {
        bail!("Expose one published OTP test vector.");
    };
    let (algorithm, secret) = match algorithm.as_str() {
        "1" => (Algorithm::Sha1, b"12345678901234567890".as_slice()),
        "256" => (
            Algorithm::Sha256,
            b"12345678901234567890123456789012".as_slice(),
        ),
        "512" => (
            Algorithm::Sha512,
            b"1234567890123456789012345678901234567890123456789012345678901234".as_slice(),
        ),
        _ => return Err(anyhow!("Unknown algorithm.")),
    };
    let factor = factor.parse()?;
    let mode = match kind.as_str() {
        "hotp" => Mode::Hotp { counter: factor },
        "totp" => Mode::Totp {
            period: period.parse()?,
        },
        _ => bail!("Unknown OTP mode."),
    };
    let account = Account::new(
        "RFC",
        "Public test vector",
        &data_encoding::BASE32_NOPAD.encode(secret),
        algorithm,
        digits.parse()?,
        mode,
    )?;
    // Match the Windows reference command's line endings without changing the code value.
    print!("{}\r\n", account.code_at(factor));
    Ok(())
}
