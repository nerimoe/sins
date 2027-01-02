//! Makes the process trust more root certificates, as sins.exe says when the game starts (the
//! state `certificates` of `sins`): those of servers that are their own authority. Nothing here
//! knows any: without a line, there are no hooks. Windows itself is left as it is.
//!
//! Only who may vouch for a server changes. Whether the certificate is for that server, is still
//! good and so on is for the program to judge, as ever.
//!
//! - What goes by Windows, such as WinHTTP, has it make a chain up to a root that it trusts
//!   (`CertGetCertificateChain`). Where that ends at none, one that ends at ours takes its place.
//! - What brings its own TLS, such as OpenSSL, reads the roots of Windows (the system store `ROOT`).
//!   It finds ours among them.

use std::ffi::{c_void, CStr};
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{GetLastError, SetLastError, FILETIME};
use windows_sys::Win32::Security::Cryptography::{
    CertAddEncodedCertificateToStore, CertAddStoreToCollection, CertCloseStore,
    CertCreateCertificateChainEngine, CertFreeCertificateChain, CertGetCertificateChain,
    CertOpenStore, CertOpenSystemStoreA, CertOpenSystemStoreW, CryptStringToBinaryA,
    CERT_CHAIN_CONTEXT, CERT_CHAIN_ENGINE_CONFIG, CERT_CHAIN_PARA, CERT_CONTEXT,
    CERT_STORE_ADD_USE_EXISTING, CERT_STORE_CREATE_NEW_FLAG, CERT_STORE_PROV_COLLECTION,
    CERT_STORE_PROV_MEMORY, CERT_TRUST_IS_PARTIAL_CHAIN, CERT_TRUST_IS_UNTRUSTED_ROOT,
    CRYPT_STRING_BASE64, HCERTCHAINENGINE, HCERTSTORE, X509_ASN_ENCODING,
};

use crate::dprintf;
use crate::pe::{hook_delayed_apply, hook_table_apply, HookSymbol};
use crate::procaddr::proc_addr_table_push;

/// The roots, and what makes chains that end at one of them and nowhere else. Both stay as long as
/// the process does.
struct Roots {
    store: HCERTSTORE,
    engine: HCERTCHAINENGINE,
}

// Windows lets any thread use them.
unsafe impl Send for Roots {}
unsafe impl Sync for Roots {}

static ROOTS: OnceLock<Roots> = OnceLock::new();

/// A certificate (DER) from a line: written in base64.
fn parse_line(line: &str) -> Result<Vec<u8>, String> {
    let mut len = 0;
    let mut decode = |out: *mut u8| unsafe {
        CryptStringToBinaryA(
            line.as_ptr(),
            line.len() as u32,
            CRYPT_STRING_BASE64,
            out,
            &mut len,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if line.is_empty() || decode(ptr::null_mut()) == 0 {
        return Err("it is not in base64".to_string());
    }
    // As many as it has said.
    let mut der = vec![0; line.len()];
    decode(der.as_mut_ptr());
    der.truncate(len as usize);
    Ok(der)
}

impl Roots {
    /// Of `lines`, and what is wrong with the others. `None` if none is any good.
    unsafe fn of<'a>(lines: impl IntoIterator<Item = &'a str>) -> (Option<Self>, Vec<String>) {
        let mut wrong = Vec::new();
        let store =
            CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, CERT_STORE_CREATE_NEW_FLAG, ptr::null());
        let mut any = false;
        for line in lines {
            let added = parse_line(line).and_then(|der| {
                let added = CertAddEncodedCertificateToStore(
                    store,
                    X509_ASN_ENCODING,
                    der.as_ptr(),
                    der.len() as u32,
                    CERT_STORE_ADD_USE_EXISTING,
                    ptr::null_mut(),
                );
                (added != 0).then_some(()).ok_or_else(|| "it is not a certificate".to_string())
            });
            match added {
                Ok(()) => any = true,
                Err(why) => {
                    let start: String = line.chars().take(16).collect();
                    wrong.push(format!("'{start}…': {why}"));
                }
            }
        }
        if !any {
            CertCloseStore(store, 0);
            return (None, wrong);
        }
        let mut config: CERT_CHAIN_ENGINE_CONFIG = std::mem::zeroed();
        config.cbSize = std::mem::size_of::<CERT_CHAIN_ENGINE_CONFIG>() as u32;
        config.hExclusiveRoot = store;
        let mut engine = 0;
        if CertCreateCertificateChainEngine(&config, &mut engine) == 0 {
            wrong.push(format!("Windows cannot use them: error {}", GetLastError()));
            CertCloseStore(store, 0);
            return (None, wrong);
        }
        (Some(Self { store, engine }), wrong)
    }
}

/// Has the process trust the certificates of `lines`, and installs the hooks if there are any. What
/// is wrong with the lines that say nothing is returned.
pub fn certs_hook_push_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_none() {
        return Vec::new();
    }
    let (roots, wrong) = unsafe { Roots::of(lines) };
    let Some(roots) = roots else { return wrong };
    if ROOTS.set(roots).is_err() {
        return wrong;
    }
    let chain = [HookSymbol::new("CertGetCertificateChain", hook_chain as *const c_void, None)];
    let stores = [
        HookSymbol::new("CertOpenSystemStoreA", hook_store_a as *const c_void, None),
        HookSymbol::new("CertOpenSystemStoreW", hook_store_w as *const c_void, None),
    ];
    unsafe {
        for syms in [&chain[..], &stores[..]] {
            hook_table_apply(ptr::null_mut(), "crypt32.dll", syms);
            proc_addr_table_push(ptr::null_mut(), "crypt32.dll", syms);
        }
        // Schannel, which does TLS for WinHTTP, has crypt32 come when it first needs it.
        hook_delayed_apply("crypt32.dll", &chain);
    }
    wrong
}

/// The chain ends at no root that is trusted, whatever else is wrong with it.
unsafe fn rootless(chain: *const CERT_CHAIN_CONTEXT) -> bool {
    let wrong = (*chain).TrustStatus.dwErrorStatus;
    wrong & (CERT_TRUST_IS_UNTRUSTED_ROOT | CERT_TRUST_IS_PARTIAL_CHAIN) != 0
}

unsafe extern "system" fn hook_chain(
    engine: HCERTCHAINENGINE,
    cert: *const CERT_CONTEXT,
    time: *const FILETIME,
    more: HCERTSTORE,
    para: *const CERT_CHAIN_PARA,
    flags: u32,
    reserved: *const c_void,
    out: *mut *mut CERT_CHAIN_CONTEXT,
) -> i32 {
    let made = CertGetCertificateChain(engine, cert, time, more, para, flags, reserved, out);
    // An engine that the program has made has roots of its own choice. Those of Windows are numbers.
    let of_windows = (0..=2).contains(&engine);
    let Some(roots) = ROOTS.get().filter(|_| made != 0 && of_windows && !out.is_null()) else {
        return made;
    };
    if (*out).is_null() || !rootless(*out) {
        return made;
    }
    let error = GetLastError();
    let mut ours = ptr::null_mut();
    if CertGetCertificateChain(roots.engine, cert, time, more, para, flags, reserved, &mut ours)
        != 0
    {
        if rootless(ours) {
            CertFreeCertificateChain(ours);
        } else {
            CertFreeCertificateChain(*out);
            *out = ours;
        }
    }
    SetLastError(error);
    made
}

/// `store`, the one that is called ROOT, with ours.
unsafe fn with_ours(store: HCERTSTORE) -> HCERTSTORE {
    let Some(roots) = ROOTS.get().filter(|_| !store.is_null()) else { return store };
    let all = CertOpenStore(CERT_STORE_PROV_COLLECTION, 0, 0, 0, ptr::null());
    if all.is_null() {
        return store;
    }
    if CertAddStoreToCollection(all, store, 0, 0) == 0
        || CertAddStoreToCollection(all, roots.store, 0, 0) == 0
    {
        CertCloseStore(all, 0);
        return store;
    }
    // The collection holds on to it.
    CertCloseStore(store, 0);
    dprintf!("Certificates: the program reads those that Windows trusts, and gets ours too\n");
    all
}

unsafe extern "system" fn hook_store_a(provider: usize, name: *const u8) -> HCERTSTORE {
    let store = CertOpenSystemStoreA(provider, name);
    match !name.is_null() && CStr::from_ptr(name.cast()).to_bytes().eq_ignore_ascii_case(b"ROOT") {
        true => with_ours(store),
        false => store,
    }
}

unsafe extern "system" fn hook_store_w(provider: usize, name: *const u16) -> HCERTSTORE {
    let store = CertOpenSystemStoreW(provider, name);
    let is_root = !name.is_null()
        && "ROOT\0".bytes().enumerate().all(|(i, c)| {
            // Stops at the end of the name, as that differs.
            u8::try_from(*name.add(i)).is_ok_and(|n| n.eq_ignore_ascii_case(&c))
        });
    match is_root {
        true => with_ours(store),
        false => store,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_certificate_in_base64() {
        assert_eq!(parse_line("MIIB").unwrap(), [0x30, 0x82, 0x01]);
        assert_eq!(parse_line("Zm8=").unwrap(), b"fo");
        assert!(parse_line("").is_err());
        assert!(parse_line("not base64!").is_err());
        let (roots, wrong) = unsafe { Roots::of(["Zm9vYmFy", "?"]) };
        assert!(roots.is_none() && wrong.len() == 2, "{wrong:?}");
    }
}
