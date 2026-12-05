# mOTP

mOTP is a desktop authenticator for Windows. It generates TOTP and HOTP codes offline, stores accounts in an encrypted local vault, and copies codes with a click. It's built in Rust with GPUI Kit.

## Screenshots

<table>
  <tr>
    <th>Accounts · Light</th>
    <th>Accounts · Dark</th>
  </tr>
  <tr>
    <td><img src="docs/screenshots/accounts-light.png" alt="mOTP light theme showing a time-based account and a counter-based account" width="370"></td>
    <td><img src="docs/screenshots/accounts-dark.png" alt="mOTP dark theme showing a time-based account and a counter-based account" width="370"></td>
  </tr>
  <tr>
    <th>Add an account</th>
    <th>Settings</th>
  </tr>
  <tr>
    <td><img src="docs/screenshots/setup-light.png" alt="Add account form with issuer, account, secret, OTP mode, and algorithm fields" width="370"></td>
    <td><img src="docs/screenshots/settings-dark.png" alt="Settings with vault options, encrypted backup controls, and theme selection" width="370"></td>
  </tr>
</table>

The screenshots use synthetic accounts. The light and dark themes use Jellykit's palette and tactile controls. [Jellykit Settings](https://jellykit.site/settings/)

## Run on Windows

Extract the Windows x64 ZIP and open `mOTP.exe`. The local release package is saved in `releases/`. The build was tested on Windows 11 x64. If Windows reports that `VCRUNTIME140.dll` is missing, install the x64 Visual C++ Redistributable. [Microsoft downloads](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist/)

The window opens centered on the primary screen and remembers its last height. Drag its top or bottom edge to resize. Close hides mOTP to the notification area. Use its tray icon to reopen the window, or choose **Quit mOTP** from the tray menu to exit.

## Use mOTP

- **Generate and copy codes.** Select the displayed OTP to copy it. With **Mask OTP codes** enabled, select once to reveal the code and again to copy it. Use the circular arrow to advance an HOTP counter. mOTP supports SHA-1, SHA-256, and SHA-512 with six- or eight-digit codes.
- **Add accounts.** Enter a Base32 setup key, paste an `otpauth://` link, or open a QR image. To scan a QR code on screen, select the QR icon on the **Add** page, position the frame, then choose **Scan QR code**. Review the result and select **Add account**.
- **Organize accounts.** Use the controls on each account to edit, remove, or export it. The ordered-list control opens search and reordering. **Change icon** supports built-in symbols, initials, and local PNG or JPEG files.
- **Back up or migrate.** Use **Settings → Backup** to create an encrypted `.motp` file or export a Certchip PEM. Restore adds missing accounts and preserves existing HOTP counters. Use the account export control to transfer an individual account by QR code or setup link.
- **Hide to the tray automatically.** **Settings → Auto-hide** hides mOTP after 100 seconds of inactivity or half a second after copying a code. It also locks a vault protected by a passphrase.

## Move accounts between mOTP and 2FAS

- **Import a `.2fas` backup.** Open **Settings → Restore**, enter the backup password if the file has one, then choose the file.
- **Export a `.2fas` backup.** Open **Settings → Backup → Export to 2FAS**, then choose **Save with password** or **Save without password**. A backup without a password stores setup keys in plaintext.

The 2FAS format transfers TOTP and HOTP accounts with their order, labels, and code settings. mOTP supports six- and eight-digit codes using SHA-1, SHA-256, or SHA-512. Groups, custom icons, and Steam tokens do not transfer.

## Vault and updates

mOTP stores the vault at `%LOCALAPPDATA%\mOTP\vault.bin`. Windows DPAPI protects it under the signed-in account. An optional vault passphrase adds Argon2id key derivation and XChaCha20-Poly1305 encryption. Portable `.motp` backups use independent passphrases with the same primitives.

After setting a vault passphrase, use **Settings → Windows account unlock** to enroll the current Windows account as a second way to unlock mOTP. After a Windows password change, use the vault passphrase and enroll again. Changing or removing the vault passphrase clears Windows account unlock. When account unlock is off, **Reset vault** is available from the locked screen and erases the accounts and passphrase after confirmation and Windows account verification.

Use **Settings → Check for updates** to find the latest stable GitHub release. For a newer version with the Windows x64 ZIP attached, **Download Windows x64 ZIP** starts the download in your browser. You can also open the release page. [mOTP GitHub Releases](https://github.com/rainxh11/motp-desktop/releases)

Use tags such as `v0.2.0` and attach `mOTP-v0.2.0-windows-x64.zip` when publishing a release. To use a distributor's HTTPS JSON feed, enter its URL in Settings. Distributors can also set a different default with `MOTP_RELEASE_FEED_URL` at build time.

A custom feed returns JSON with a semantic version and an HTTPS release page.

```json
{"version":"0.2.0","release_url":"https://releases.example.test/motp"}
```

## Build from source

Use the x64 Rust MSVC toolchain and the Windows SDK from Visual Studio Build Tools.

```powershell
cargo build --release --locked --manifest-path rust/app/Cargo.toml
& ./rust/app/target/release/motp.exe
```

## Verification

```powershell
cargo test --locked --manifest-path rust/app/Cargo.toml
cargo build --locked --manifest-path rust/app/Cargo.toml --example otp_probe
rust-anything.cmd app replay verification --build (Resolve-Path rust/app/target/debug/examples/otp_probe.exe).Path
cargo build --locked --manifest-path rust/app/Cargo.toml --example legacy_backup_probe
rust-anything.cmd app replay verification/legacy --build (Resolve-Path rust/app/target/debug/examples/legacy_backup_probe.exe).Path
```

To render Accounts, Settings, Add account, and Backups in both themes and check native window behavior on Windows, run the optional DirectX test. It uses an isolated vault containing public test keys.

```powershell
$env:MOTP_VISUAL_OUTPUT = (New-Item -ItemType Directory -Force .analysis/compact-verification).FullName
cargo test --locked --manifest-path rust/app/Cargo.toml --features visual-verification --bin motp view::visual_tests::renders_both_themes -- --ignored --exact
```

The recorded cases use only the public test keys from RFC 4226 and RFC 6238. The probe invokes the Rust library that the app uses to calculate codes. To repeat the reference capture with Certchip installed, run:

```powershell
rust-anything.cmd app record verification --inputs (Resolve-Path verification/otp-cases.jsonl).Path --no-traps --name otp_probe -- python otpkey_probe.py
rust-anything.cmd app replay verification
```

See the [local HTTPS update check](verification/release-feed.md) for the simulated release cases. The [port notes](rust/PORT.md) record the original artifacts and the scope of the comparisons.

## License

The mOTP source code is available under the [MIT License](LICENSE). Inter Variable is distributed under the [SIL Open Font License](rust/app/assets/Inter-OFL.txt). The project's copy of the GPUI Windows backend uses the [Apache License 2.0](rust/vendor/gpui-pre-windows/LICENSE-APACHE). The Windows ZIP includes notices for its bundled third-party components, including the Lucide icons and Rust libraries.
