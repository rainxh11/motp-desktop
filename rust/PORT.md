# Port notes

The installed Windows executable is a PE/x64 .NET single-file bundle, manifest version 6. Its managed `OTPKEY.Authenticator.dll` has SHA-256 `39a86235242a7de539ab4f7cd7f3266def4d8d8bbaa3959570ed883e59cb6fed` and MVID `74623505-cdce-4c77-92e4-f949bf496bce`. REA inspected the installed directory, cataloged the managed CIL and P/Invoke declarations, and inventoried exports in the companion native `otpkey.dll` (SHA-256 `1d6cf8a735b57dcdfa9c992be430d9b122e602c3f287f0474c76244aac640e65`). The local .NET bundle and ILSpy C# reconstruction are in `.analysis/`. REA matched the three decompiled OTP wrappers to their method tokens, signatures, and CIL hashes.

| Original evidence | Rust implementation |
| --- | --- |
| `CardModel.UpdateOtpCode` and the `DllCommand` HOTP/TOTP wrappers | RFC code generation and display rollover in `app/src/otp.rs` |
| `QrScanWindow.ScreenCapture` and `CardModel.GetOtpAuthUri` | Movable and resizable screen scan frame, account review, QR image import, standard setup links, manual entry, and QR export |
| `CardViewModel` add, edit, delete, and reorder paths | GPUI Kit account views and encrypted atomic persistence |
| `SettingsView` backup/restore and dedicated passcode views | mOTP and Certchip PEM backup/restore, and Windows-local vault with optional encryption passphrase |
| `AuthWindow`, `WindowsAuth`, the account-authentication switch, and the locked-screen reset | Opt-in alternate unlock and confirmed vault reset using the native Windows credential prompt and the current Windows account SID |
| `SettingsView` release availability check and confirmation dialog | Manual HTTPS release metadata check and an explicit action to open the release page |
| `MainWindow` idle timer, position tracking, and `CardView` clipboard copy | Auto-hide with a five-second countdown, hide after copying, and a centered main window with a remembered height |

rust-anything analyzed the 66 decompiled C# files. Its source analyzer classified the recovered project as a library because it did not recognize the generated WPF entry point. Its whole-app recorder accepts CLI or HTTP flows. The differential suite uses a small CLI adapter around Certchip's native HOTP and fixed-time TOTP exports, and a Rust probe linked to mOTP's production OTP module. The cases cover a complete RFC HOTP sample, multiple TOTP periods, all three hash algorithms, time-step boundaries, and timestamps beyond 32-bit range.

The Rust probe matches 43 of 49 recorded cases. Three cases use timestamp zero, which the vendor DLL interprets as the current time while mOTP treats it as the Unix epoch. The original replay itself matches 46 of 49 because of those three time-dependent cases. In the other three cases, the vendor truncates Unix seconds to an unsigned 32-bit value. mOTP uses 64-bit timestamps and passes the future-date test vectors in RFC 6238. This comparison covers OTP values. The desktop UI, storage, and file workflows have separate checks.

REA's native pseudocode route was unavailable on this Windows host because no compatible deep decompiler was configured. REA verified the companion DLL's export addresses and PE sections. Targeted LLVM disassembly and synthetic native calls covered the PEM backup path. The Rust implementation reads and writes Certchip PEM using the supplied backup passphrase. The mOTP backup format remains the default.

The PEM differential fixtures cover TOTP, HOTP, Unicode labels and passphrases, and an empty vault. rust-anything matched all four synthetic fixtures against the installed DLL. The DLL also decrypted all four Rust exports and returned the expected account records. mOTP preserves the HOTP mode written in the PEM record. The recovered Certchip Windows restore code constructs a default TOTP account and omits assigning the record's `mode`, so round-tripping a HOTP backup through that version of the original UI may display it as TOTP.

REA confirmed that Certchip asks for the current Windows identity's password through `AuthWindow`, validates it through `PrincipalContext`, and uses that result as an alternate passcode gate. mOTP prompts through Windows CredUI and checks that the successful Windows logon token belongs to the current account. When the user opts in, mOTP creates a random vault key, wraps it independently under the mOTP passphrase and Windows password, and protects the complete envelope with DPAPI. Existing passphrase vaults retain their original format until account unlock is enabled. Changing the mOTP passphrase clears the Windows slot, and changing the Windows password requires re-enrollment after unlocking with the mOTP passphrase.

The vault tests cover both key slots, enabling and disabling Windows unlock, rejected credentials at the vault boundary, persisted changes after recovery, and resetting an isolated vault. Windows packed and unpacked a synthetic Unicode credential through the native credential APIs. The desktop test passes fixture results to the same handler as the native prompt and verifies cancellation, enrollment, rejection after a password change, and reopening Accounts with the saved entries. The live Windows SID comparison has a local test. A successful interactive password prompt still requires verification with a real Windows account.

To verify the native prompt with a fresh vault, start the package in an isolated profile from the repository root in PowerShell 7.

```powershell
$profilePath = (New-Item -ItemType Directory -Force (Join-Path '.analysis' ('windows-auth-' + [guid]::NewGuid()))).FullName
Start-Process -FilePath (Resolve-Path dist/windows-x64/mOTP.exe).Path -Environment @{LOCALAPPDATA = $profilePath}
```

Set a vault passphrase and enable **Settings → Windows account unlock**. Complete the native Windows prompt locally. Choose **Lock vault**, then **Use Windows account**. The check passes when the Accounts view reopens. Choose **Quit mOTP** from its tray menu to exit the test instance.

REA matched Certchip's icon selection handlers to the image resize and Base64 PNG calls. mOTP uses its own issuer symbols and lets users select a local PNG or JPEG. Both backup formats preserve custom icons as PNG artwork. The mOTP format also preserves its built-in symbol choices. Certchip resource names are retained as text for PEM re-export and shown as mOTP symbols or initials. The installed Certchip DLL decrypted an mOTP export and returned a valid 50 × 50 inline PNG.

The installed Windows assembly stores an `IsGoogleFirebase` flag. The current managed call inventory ends at settings notification, and the recovered issuer list includes push artwork. The `IsUpgradeFeatures` setter in this build always sets the flag to true.

The installed Settings upgrade action fetches the Certchip Windows version file and asks before opening the vendor site. mOTP uses the same on-demand interaction with a configurable HTTPS JSON feed. The local Postman simulation exercised a newer version, an equal version, invalid metadata, HTTP 503, and HTTP 302 over TLS. The package has no live public feed configured.

REA matched the desktop behaviors to `AutoHideTimer_Tick` (`0x0600004c`), `Window_LocationChanged` (`0x06000053`), `Window_SizeChanged` (`0x06000054`), and `OnClipboardCopy` (`0x06000094`) in the managed assembly above.

REA matched the region scan to `QrScanWindow.ScreenCapture` (`0x0600006e`). mOTP scans the selected rectangle on demand and opens account review before writing to the vault. It preserves the original Certchip icon hints as legacy names mapped to mOTP symbols. The Windows desktop test shows two synthetic QR codes, verifies the frame selects only the code inside it, and checks that saving preserves the selected account’s algorithm, digits, counter, and setup key.

The application uses GPUI Kit’s rendering and unstyled text-editing primitives beneath mOTP’s own Jellykit presentation. The compact layout follows the installed authenticator’s top navigation, two-row account entries, stacked Add form, and Settings controls. The displayed OTP copies directly and uses Jellykit’s offset shadow and mint fill for hover, press, and copy feedback. The DirectX test renders both palettes and checks that the code moves on press. It also exercises centered launch, vertical-only resizing, closing to the tray, tray auto-hide, and QR capture. The headless UI test checks what clicking the displayed code writes to the clipboard and exercises masked-code reveal. The documented DirectX command writes captures to `.analysis/compact-verification/`.
