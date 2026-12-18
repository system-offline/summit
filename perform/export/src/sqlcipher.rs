//! SQLCipher 4 page encryption for OneLibrary's `exportLibrary.db`, in pure Rust.
//!
//! Why not link SQLCipher: the only Rust OneLibrary writer (`rbox-onelib`) pins a SQLCipher build of
//! `libsqlite3-sys` that cannot coexist with `summit_core`'s bundled SQLite (Cargo allows one `links = "sqlite3"`).
//! So the database is built as a plain SQLite file (with 80 reserved bytes per page) and then encrypted page by
//! page here; `decrypt` reverses it for verification. Interop is tested against real SQLCipher (rbox) — see
//! `tests/` and the report.
//!
//! SQLCipher 4 defaults: PBKDF2-HMAC-SHA512 with 256 000 iterations derives the AES-256 key from the passphrase
//! and the 16-byte salt (the first 16 bytes of the file); the HMAC key is PBKDF2-HMAC-SHA512(key, salt ^ 0x3a, 2
//! iterations). Pages are 4096 bytes; each ends with a 16-byte IV and a 64-byte HMAC-SHA512 over
//! `ciphertext || IV || page_number (u32 LE, 1-based)`. Page 1 keeps the salt in bytes 0..16 and encrypts the rest.

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use sha2::Sha512;

pub const PAGE_SIZE: usize = 4096;
pub const RESERVE: usize = 80; // 16 IV + 64 HMAC
const SALT: usize = 16;
const KDF_ITER: u32 = 256_000;

type Enc = cbc::Encryptor<aes::Aes256>;
type Dec = cbc::Decryptor<aes::Aes256>;

/// OneLibrary's passphrase (rekordbox's export key; the same constant `rbox-onelib` uses, stored shifted by one).
pub fn onelibrary_key() -> String {
    const MAGIC: &str = "s9heeos5l958941bs7dr{cll1fm7rzunc4usccy916kn85wf{75j6p9gosrszrmt";
    MAGIC.bytes().map(|b| (b - 1) as char).collect()
}

struct Keys {
    enc: [u8; 32],
    mac: [u8; 32],
}

fn derive(pass: &str, salt: &[u8]) -> Keys {
    let mut enc = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(pass.as_bytes(), salt, KDF_ITER, &mut enc);
    let msalt: Vec<u8> = salt.iter().map(|b| b ^ 0x3a).collect();
    let mut mac = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(&enc, &msalt, 2, &mut mac);
    Keys { enc, mac }
}

fn page_mac(keys: &Keys, cipher_and_iv: &[u8], pgno: u32) -> [u8; 64] {
    let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&keys.mac).expect("hmac key");
    m.update(cipher_and_iv);
    m.update(&pgno.to_le_bytes());
    m.finalize().into_bytes().into()
}

/// Encrypt a plain SQLite database image (page size 4096, reserved bytes 80) with `pass`.
pub fn encrypt(plain: &[u8], pass: &str) -> Result<Vec<u8>, String> {
    if plain.len() < 100 || &plain[..16] != b"SQLite format 3\0" {
        return Err("not a SQLite database".into());
    }
    let page_size = u16::from_be_bytes([plain[16], plain[17]]) as usize;
    if page_size != PAGE_SIZE {
        return Err(format!("page size {page_size}, need {PAGE_SIZE}"));
    }
    if plain[20] as usize != RESERVE {
        return Err(format!("reserved bytes {}, need {RESERVE}", plain[20]));
    }
    if plain.len() % PAGE_SIZE != 0 {
        return Err("file is not a whole number of pages".into());
    }
    let mut salt = [0u8; SALT];
    getrandom::getrandom(&mut salt).map_err(|e| e.to_string())?;
    let keys = derive(pass, &salt);
    let mut out = vec![0u8; plain.len()];
    for (i, page) in plain.chunks(PAGE_SIZE).enumerate() {
        let pgno = i as u32 + 1;
        let off = if i == 0 { SALT } else { 0 };
        let data_end = PAGE_SIZE - RESERVE;
        let mut iv = [0u8; 16];
        getrandom::getrandom(&mut iv).map_err(|e| e.to_string())?;
        let o = &mut out[i * PAGE_SIZE..(i + 1) * PAGE_SIZE];
        if i == 0 {
            o[..SALT].copy_from_slice(&salt);
        }
        let n = data_end - off;
        Enc::new(&keys.enc.into(), &iv.into())
            .encrypt_padded_b2b_mut::<NoPadding>(&page[off..data_end], &mut o[off..data_end])
            .map_err(|e| format!("encrypt: {e}"))?;
        debug_assert_eq!(n % 16, 0);
        o[data_end..data_end + 16].copy_from_slice(&iv);
        let mac = page_mac(&keys, &o[off..data_end + 16], pgno);
        o[data_end + 16..].copy_from_slice(&mac);
    }
    Ok(out)
}

/// Decrypt a SQLCipher 4 database (default settings) to a plain SQLite image. Fails on a wrong key or a damaged
/// page (HMAC mismatch).
pub fn decrypt(enc: &[u8], pass: &str) -> Result<Vec<u8>, String> {
    if enc.len() < PAGE_SIZE || enc.len() % PAGE_SIZE != 0 {
        return Err(format!("size {} is not a whole number of {PAGE_SIZE}-byte pages", enc.len()));
    }
    let keys = derive(pass, &enc[..SALT]);
    let mut out = vec![0u8; enc.len()];
    for (i, page) in enc.chunks(PAGE_SIZE).enumerate() {
        let pgno = i as u32 + 1;
        let off = if i == 0 { SALT } else { 0 };
        let data_end = PAGE_SIZE - RESERVE;
        let mac = page_mac(&keys, &page[off..data_end + 16], pgno);
        if mac[..] != page[data_end + 16..] {
            return Err(format!("page {pgno}: HMAC mismatch (wrong key or damaged file)"));
        }
        let iv: [u8; 16] = page[data_end..data_end + 16].try_into().unwrap();
        let o = &mut out[i * PAGE_SIZE..(i + 1) * PAGE_SIZE];
        Dec::new(&keys.enc.into(), &iv.into())
            .decrypt_padded_b2b_mut::<NoPadding>(&page[off..data_end], &mut o[off..data_end])
            .map_err(|e| format!("decrypt: {e}"))?;
        if i == 0 {
            o[..16].copy_from_slice(b"SQLite format 3\0");
        }
        // Reserved area: SQLite ignores it; keep zeros.
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_ascii() {
        let k = onelibrary_key();
        assert_eq!(k.len(), 64);
        assert!(k.starts_with("r8gddnr4k847830ar6cqzbkk0el6qytmb3trbbx805jm74vez64i5o8fnrqryqls"));
    }
}
