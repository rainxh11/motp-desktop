use anyhow::{Context, Result, ensure};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, HANDLE, HWND},
    Security::{
        Credentials::{
            CREDUI_INFOW, CREDUIWIN_GENERIC, CredUIPromptForWindowsCredentialsW,
            CredUnPackAuthenticationBufferW,
        },
        EqualSid, GetTokenInformation, LOGON32_LOGON_NETWORK, LOGON32_PROVIDER_DEFAULT, LogonUserW,
        TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::{
        Com::CoTaskMemFree,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};
use zeroize::{Zeroize, Zeroizing};

pub struct VerifiedPassword(Zeroizing<String>);

impl VerifiedPassword {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[cfg(all(test, feature = "visual-verification"))]
    pub(crate) fn from_fixture(password: &str) -> Self {
        Self(Zeroizing::new(password.to_owned()))
    }
}

struct CredentialBuffer {
    pointer: *mut c_void,
    size: u32,
}

impl CredentialBuffer {
    fn unpack(&mut self) -> Result<UnpackedCredentials> {
        ensure!(
            !self.pointer.is_null() && self.size > 0,
            "Windows did not return account credentials."
        );
        // SAFETY: CredUI returned this allocation and its byte length to this caller.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(self.pointer.cast::<u8>(), self.size as usize)
        };
        unpack_credentials(bytes)
    }
}

impl Drop for CredentialBuffer {
    fn drop(&mut self) {
        if !self.pointer.is_null() {
            // SAFETY: CredUI allocated this buffer and gave the app ownership and its length.
            unsafe {
                std::slice::from_raw_parts_mut(self.pointer.cast::<u8>(), self.size as usize)
                    .zeroize();
                CoTaskMemFree(self.pointer);
            }
        }
    }
}

struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: This handle was acquired by a successful Win32 logon or token query.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct UnpackedCredentials {
    user: String,
    domain: String,
    password: Zeroizing<Vec<u16>>,
}

pub fn prompt(owner: isize, message: &str) -> Result<Option<VerifiedPassword>> {
    let caption = wide("mOTP");
    let message = wide(message);
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner as HWND,
        pszMessageText: message.as_ptr(),
        pszCaptionText: caption.as_ptr(),
        hbmBanner: null_mut(),
    };
    let mut blob = CredentialBuffer {
        pointer: null_mut(),
        size: 0,
    };
    let mut package = 0;
    // SAFETY: All pointer arguments reference the live request or its owned output fields.
    let status = unsafe {
        CredUIPromptForWindowsCredentialsW(
            &info,
            0,
            &mut package,
            null(),
            0,
            &mut blob.pointer,
            &mut blob.size,
            null_mut(),
            CREDUIWIN_GENERIC,
        )
    };
    if status == ERROR_CANCELLED {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32))
            .context("Could not open Windows sign-in.");
    }
    let credentials = blob.unpack()?;
    drop(blob);
    validate_current_account(
        &credentials.user,
        &credentials.domain,
        &credentials.password,
    )?;
    Ok(Some(VerifiedPassword(Zeroizing::new(String::from_utf16(
        until_nul(&credentials.password),
    )?))))
}

fn unpack_credentials(buffer: &mut [u8]) -> Result<UnpackedCredentials> {
    let mut user = vec![0u16; 1024];
    let mut domain = vec![0u16; 1024];
    let mut password = Zeroizing::new(vec![0u16; 1024]);
    let (mut user_len, mut domain_len, mut password_len) = (
        user.len() as u32,
        domain.len() as u32,
        password.len() as u32,
    );
    let length = u32::try_from(buffer.len()).context("Windows credentials are too large.")?;
    // SAFETY: The supplied slices are writable for their advertised lengths.
    let unpacked = unsafe {
        CredUnPackAuthenticationBufferW(
            0,
            buffer.as_mut_ptr().cast(),
            length,
            user.as_mut_ptr(),
            &mut user_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            password.as_mut_ptr(),
            &mut password_len,
        )
    };
    if unpacked == 0 {
        return Err(std::io::Error::last_os_error())
            .context("Windows did not return usable account credentials.");
    }
    ensure!(password[0] != 0, "Enter your Windows account password.");
    Ok(UnpackedCredentials {
        user: String::from_utf16(until_nul(&user))?,
        domain: String::from_utf16(until_nul(&domain))?,
        password,
    })
}

fn validate_current_account(user: &str, domain: &str, password: &[u16]) -> Result<()> {
    let (user, domain) = logon_identity(user, domain);
    let user = wide(user);
    let domain = domain.map(wide);
    let mut token = null_mut();
    // SAFETY: Strings are NUL-terminated and the output points to a writable HANDLE.
    let logged_on = unsafe {
        LogonUserW(
            user.as_ptr(),
            domain.as_ref().map_or(null(), |d| d.as_ptr()),
            password.as_ptr(),
            LOGON32_LOGON_NETWORK,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    };
    ensure!(
        logged_on != 0,
        "Windows could not verify the account password."
    );
    let token = Token(token);
    ensure!(
        same_account(&token, &process_token()?)?,
        "Sign in with the Windows account that is running mOTP."
    );
    Ok(())
}

fn process_token() -> Result<Token> {
    let mut current = null_mut();
    // SAFETY: The current-process pseudo handle is valid and current is a writable HANDLE.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut current) } == 0 {
        return Err(std::io::Error::last_os_error())
            .context("Could not identify the signed-in Windows account.");
    }
    Ok(Token(current))
}

fn same_account(supplied: &Token, current: &Token) -> Result<bool> {
    let supplied_user = token_user(supplied)?;
    let current_user = token_user(current)?;
    // SAFETY: Both aligned buffers contain a TOKEN_USER and its SID, returned by Windows.
    let same = unsafe {
        EqualSid(
            (*supplied_user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            (*current_user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
        )
    };
    Ok(same != 0)
}

fn token_user(token: &Token) -> Result<Vec<usize>> {
    let mut length = 0;
    // SAFETY: A NULL buffer with zero length requests the required size.
    unsafe {
        GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut length);
    }
    ensure!(
        length as usize >= size_of::<TOKEN_USER>(),
        "Windows did not return account identity information."
    );
    let mut buffer = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
    // SAFETY: The allocation is suitably aligned and covers the advertised byte length.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            length,
            &mut length,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error())
            .context("Could not read the Windows account identity.");
    }
    Ok(buffer)
}

fn logon_identity<'a>(user: &'a str, domain: &'a str) -> (&'a str, Option<&'a str>) {
    if let Some((domain, user)) = user.split_once('\\') {
        return (user, Some(domain));
    }
    if !domain.is_empty() {
        return (user, Some(domain));
    }
    if user.contains('@') {
        return (user, None);
    }
    (user, Some("."))
}

fn until_nul(value: &[u16]) -> &[u16] {
    value.split(|unit| *unit == 0).next().unwrap_or_default()
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{logon_identity, process_token, same_account, unpack_credentials, until_nul, wide};
    use windows_sys::Win32::{
        Foundation::ERROR_INSUFFICIENT_BUFFER,
        Security::Credentials::{CRED_PACK_GENERIC_CREDENTIALS, CredPackAuthenticationBufferW},
    };
    use zeroize::Zeroizing;

    #[test]
    fn sends_windows_the_correct_local_domain_and_account_forms() {
        assert_eq!(logon_identity("name", ""), ("name", Some(".")));
        assert_eq!(logon_identity("DOMAIN\\name", ""), ("name", Some("DOMAIN")));
        assert_eq!(logon_identity("name", "DOMAIN"), ("name", Some("DOMAIN")));
        assert_eq!(
            logon_identity("name@example.test", ""),
            ("name@example.test", None)
        );
        assert_eq!(
            logon_identity("MicrosoftAccount\\name@example.test", ""),
            ("name@example.test", Some("MicrosoftAccount"))
        );
    }

    #[test]
    fn windows_returns_equal_sids_for_two_handles_to_this_account() {
        let first = process_token().unwrap();
        let second = process_token().unwrap();
        assert!(same_account(&first, &second).unwrap());
    }

    #[test]
    fn windows_unpacks_the_generic_credential_format() {
        let user = wide("EXAMPLE\\testuser");
        let password = Zeroizing::new(wide("Fixture-Äل"));
        let mut length = 0;
        // SAFETY: All string pointers are terminated and the null output requests the size.
        let packed = unsafe {
            CredPackAuthenticationBufferW(
                CRED_PACK_GENERIC_CREDENTIALS,
                user.as_ptr(),
                password.as_ptr(),
                std::ptr::null_mut(),
                &mut length,
            )
        };
        assert_eq!(packed, 0);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(ERROR_INSUFFICIENT_BUFFER as i32)
        );
        let mut buffer = Zeroizing::new(vec![0; length as usize]);
        // SAFETY: The allocated buffer is writable for the size requested by Windows.
        let packed = unsafe {
            CredPackAuthenticationBufferW(
                CRED_PACK_GENERIC_CREDENTIALS,
                user.as_ptr(),
                password.as_ptr(),
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        assert_ne!(packed, 0);
        let unpacked = unpack_credentials(&mut buffer[..length as usize]).unwrap();
        assert_eq!(
            logon_identity(&unpacked.user, &unpacked.domain),
            ("testuser", Some("EXAMPLE"))
        );
        assert!(until_nul(&unpacked.password) == until_nul(&password));
    }
}
