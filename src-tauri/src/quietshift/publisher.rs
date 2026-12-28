//! Authenticode with one application-private trust anchor. This never changes
//! any Windows trust store. The same verifier runs on the release machine.
use base64ct::{Base64, Encoding};
use std::{ffi::c_void, mem::size_of, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::{HRESULT, PCWSTR, PSTR},
    Win32::{
        Foundation::{E_FAIL, HWND, S_OK},
        Security::{Cryptography::*, WinTrust::*},
    },
};

const PIN: &str = include_str!("publisher.b64");

struct Anchor(HCERTSTORE);
impl Drop for Anchor {
    fn drop(&mut self) {
        unsafe {
            let _ = CertCloseStore(self.0, 0);
        }
    }
}
struct Engine(HCERTCHAINENGINE);
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            CertFreeCertificateChainEngine(self.0);
        }
    }
}

struct Check<'a> {
    certificate: &'a [u8],
    accepted: bool,
}

// WinTrust's generic provider verifies the PE digest and signer signature.
// Apply Authenticode policy to the resulting chain, and require that the
// actual leaf in that chain is the project certificate, byte for byte.
unsafe extern "system" fn policy(
    provider: *mut CRYPT_PROVIDER_DATA,
    step_error: u32,
    _registry: u32,
    count: u32,
    signers: *mut *mut WTD_GENERIC_CHAIN_POLICY_SIGNER_INFO,
    context: *mut c_void,
) -> HRESULT {
    if provider.is_null() || step_error != 0 || count != 1 || signers.is_null() || context.is_null()
    {
        return E_FAIL;
    }
    let Some(signer) = (*signers).as_ref() else {
        return E_FAIL;
    };
    let Some(info) = signer.pMsgSignerInfo.as_ref() else {
        return E_FAIL;
    };
    let Some(chain) = signer.pChainContext.as_ref() else {
        return E_FAIL;
    };
    if signer.dwError != 0
        || signer.dwSignerType != 0
        || chain.TrustStatus.dwErrorStatus != 0
        || chain.cChain != 1
        || chain.rgpChain.is_null()
        || info.HashAlgorithm.pszObjId.is_null()
        || info.HashAlgorithm.pszObjId.as_bytes() != szOID_NIST_sha256.as_bytes()
    {
        return E_FAIL;
    }
    let Some(single) = (*chain.rgpChain).as_ref() else {
        return E_FAIL;
    };
    if single.cElement != 1 || single.rgpElement.is_null() {
        return E_FAIL;
    }
    let Some(leaf) = (*single.rgpElement).as_ref() else {
        return E_FAIL;
    };
    let Some(cert) = leaf.pCertContext.as_ref() else {
        return E_FAIL;
    };
    let check = &mut *context.cast::<Check<'_>>();
    if cert.pbCertEncoded.is_null()
        || cert.cbCertEncoded as usize != check.certificate.len()
        || std::slice::from_raw_parts(cert.pbCertEncoded, check.certificate.len())
            != check.certificate
        || cert.pCertInfo.is_null()
        || CertVerifyTimeValidity(None, cert.pCertInfo) != 0
    {
        return E_FAIL;
    }
    let mut extra = AUTHENTICODE_EXTRA_CERT_CHAIN_POLICY_PARA {
        cbSize: size_of::<AUTHENTICODE_EXTRA_CERT_CHAIN_POLICY_PARA>() as u32,
        pSignerInfo: signer.pMsgSignerInfo,
        ..Default::default()
    };
    let para = CERT_CHAIN_POLICY_PARA {
        cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
        pvExtraPolicyPara: std::ptr::addr_of_mut!(extra).cast(),
        ..Default::default()
    };
    let mut status = CERT_CHAIN_POLICY_STATUS {
        cbSize: size_of::<CERT_CHAIN_POLICY_STATUS>() as u32,
        ..Default::default()
    };
    if !CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_AUTHENTICODE, chain, &para, &mut status)
        .as_bool()
        || status.dwError != 0
    {
        return E_FAIL;
    }
    check.accepted = true;
    S_OK
}

pub fn verify(path: &Path) -> bool {
    let Ok(pin) = Base64::decode_vec(PIN.trim()) else {
        return false;
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // The store, engine, callback data, and UTF-16 path remain alive for the
    // synchronous call. WINTRUST_DATA uses WTD_STATEACTION_IGNORE (no retained
    // handle). No network lookup or shared certificate store is needed.
    unsafe {
        let Ok(store) = CertOpenStore(
            CERT_STORE_PROV_MEMORY,
            X509_ASN_ENCODING,
            HCRYPTPROV_LEGACY::default(),
            CERT_STORE_CREATE_NEW_FLAG,
            None,
        ) else {
            return false;
        };
        let store = Anchor(store);
        if CertAddEncodedCertificateToStore(
            store.0,
            X509_ASN_ENCODING,
            &pin,
            CERT_STORE_ADD_NEW,
            None,
        )
        .is_err()
        {
            return false;
        }
        let config = CERT_CHAIN_ENGINE_CONFIG {
            cbSize: size_of::<CERT_CHAIN_ENGINE_CONFIG>() as u32,
            hExclusiveRoot: store.0,
            dwFlags: CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL,
            ..Default::default()
        };
        let mut engine = HCERTCHAINENGINE::default();
        if CertCreateCertificateChainEngine(&config, &mut engine).is_err() {
            return false;
        }
        let engine = Engine(engine);
        let mut oid = PSTR(szOID_PKIX_KP_CODE_SIGNING.0.cast_mut());
        let mut usage = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            RequestedUsage: CERT_USAGE_MATCH {
                dwType: USAGE_MATCH_TYPE_AND,
                Usage: CTL_USAGE {
                    cUsageIdentifier: 1,
                    rgpszUsageIdentifier: &mut oid,
                },
            },
        };
        let mut create = WTD_GENERIC_CHAIN_POLICY_CREATE_INFO {
            Anonymous: WTD_GENERIC_CHAIN_POLICY_CREATE_INFO_0 {
                cbSize: size_of::<WTD_GENERIC_CHAIN_POLICY_CREATE_INFO>() as u32,
            },
            hChainEngine: engine.0,
            pChainPara: &mut usage,
            dwFlags: CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL
                | CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE
                | CERT_CHAIN_DISABLE_AIA,
            ..Default::default()
        };
        let mut check = Check {
            certificate: &pin,
            accepted: false,
        };
        let mut config = WTD_GENERIC_CHAIN_POLICY_DATA {
            Anonymous: WTD_GENERIC_CHAIN_POLICY_DATA_0 {
                cbSize: size_of::<WTD_GENERIC_CHAIN_POLICY_DATA>() as u32,
            },
            pSignerChainInfo: &mut create,
            pfnPolicyCallback: Some(policy),
            pvPolicyArg: std::ptr::addr_of_mut!(check).cast(),
            ..Default::default()
        };
        let mut file = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(path.as_ptr()),
            ..Default::default()
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            pPolicyCallbackData: std::ptr::addr_of_mut!(config).cast(),
            dwUIChoice: WTD_UI_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        };
        let result = WinVerifyTrust(
            HWND::default(),
            &mut { WINTRUST_ACTION_GENERIC_CHAIN_VERIFY },
            std::ptr::addr_of_mut!(data).cast(),
        );
        result == 0 && check.accepted
    }
}
