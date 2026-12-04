use base64::{engine::general_purpose::STANDARD as B64, Engine};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

pub fn protect(plain: &str) -> Result<String, String> {
    unsafe {
        let input = plain.as_bytes();
        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        if CryptProtectData(
            &mut in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut out_blob,
        ) == 0
        {
            return Err("CryptProtectData failed".into());
        }
        let bytes = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(out_blob.pbData as *mut core::ffi::c_void);
        Ok(B64.encode(bytes))
    }
}

pub fn unprotect(blob: &str) -> Result<String, String> {
    let raw = B64.decode(blob.trim()).map_err(|e| format!("blob base64: {e}"))?;
    unsafe {
        let mut in_blob = CRYPT_INTEGER_BLOB {
            cbData: raw.len() as u32,
            pbData: raw.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        if CryptUnprotectData(
            &mut in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut out_blob,
        ) == 0
        {
            return Err("CryptUnprotectData failed".into());
        }
        let bytes = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(out_blob.pbData as *mut core::ffi::c_void);
        String::from_utf8(bytes).map_err(|e| format!("blob utf8: {e}"))
    }
}
