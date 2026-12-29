//! Per-user Windows secrets. Each feature supplies its own purpose string.
use super::error::{AppError, AppResult};
use base64ct::{Base64, Encoding};

pub(crate) fn protect(plain: &str, purpose: &[u8]) -> AppResult<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if plain.is_empty() {
        return Ok(String::new());
    }
    let mut input_bytes = plain.as_bytes().to_vec();
    let mut entropy_bytes = purpose.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: input_bytes.len() as u32,
        pbData: input_bytes.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| AppError::System(format!("Windows DPAPI 加密密钥失败: {e}")))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = Base64::encode_string(slice);
        let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
        Ok(encoded)
    }
}

pub(crate) fn unprotect(b64: &str, purpose: &[u8]) -> Option<String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if b64.trim().is_empty() {
        return Some(String::new());
    }
    let mut enc_bytes = Base64::decode_vec(b64).ok()?;
    let mut entropy_bytes = purpose.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: enc_bytes.len() as u32,
        pbData: enc_bytes.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .is_err()
        {
            return None;
        }
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let plain = String::from_utf8(slice.to_vec()).ok();
        let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
        plain
    }
}
