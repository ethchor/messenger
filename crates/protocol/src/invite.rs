//! Invite codes: what someone types to sign up on a server that lets people
//! in by invitation. 80 random bits, written as four groups of four in
//! Crockford's base32, which leaves out I, L, O and U so no two characters
//! look alike. Reading one back forgives case, spaces, dashes, and O, I or L
//! typed for 0 or 1.

/// Random bytes in a code.
pub const INVITE_BYTES: usize = 10;
/// How long a code works.
pub const INVITE_TTL_MS: u64 = 7 * 24 * 3600 * 1000;
/// Most codes one account may have waiting to be used.
pub const MAX_OPEN_INVITES: usize = 10;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in a code, without its dashes.
const CODE_CHARS: usize = INVITE_BYTES * 8 / 5;

/// Writes random bytes as a code: "XXXX-XXXX-XXXX-XXXX".
pub fn format_invite(bytes: &[u8; INVITE_BYTES]) -> String {
    let bits = bytes.iter().fold(0u128, |acc, &b| (acc << 8) | u128::from(b));
    let chars: Vec<u8> =
        (0..CODE_CHARS).map(|i| ALPHABET[((bits >> (5 * (CODE_CHARS - 1 - i))) & 31) as usize]).collect();
    grouped(&chars)
}

/// The code someone typed, in the form it was written in, or `None` if it
/// can't be one.
pub fn normalize_invite(text: &str) -> Option<String> {
    let mut chars = Vec::with_capacity(CODE_CHARS);
    for c in text.chars() {
        let c = match c.to_ascii_uppercase() {
            ' ' | '-' | '\t' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c if c.is_ascii() && ALPHABET.contains(&(c as u8)) => c,
            _ => return None,
        };
        chars.push(c as u8);
    }
    (chars.len() == CODE_CHARS).then(|| grouped(&chars))
}

fn grouped(chars: &[u8]) -> String {
    chars.chunks(4).map(|group| String::from_utf8_lossy(group).into_owned()).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_four_groups_of_four() {
        assert_eq!(format_invite(&[0; INVITE_BYTES]), "0000-0000-0000-0000");
        assert_eq!(format_invite(&[0xff; INVITE_BYTES]), "ZZZZ-ZZZZ-ZZZZ-ZZZZ");
        // Every bit lands somewhere: 0x01 at the end is the last character.
        let mut one = [0u8; INVITE_BYTES];
        one[INVITE_BYTES - 1] = 1;
        assert_eq!(format_invite(&one), "0000-0000-0000-0001");
        one = [0; INVITE_BYTES];
        one[0] = 0x80;
        assert_eq!(format_invite(&one), "G000-0000-0000-0000");
    }

    #[test]
    fn typing_is_forgiving() {
        let code = format_invite(&[0x3a, 0x91, 0x07, 0xc2, 0x5e, 0xd4, 0x18, 0xb6, 0x2f, 0x70]);
        assert_eq!(normalize_invite(&code).as_deref(), Some(code.as_str()));
        assert_eq!(normalize_invite(&code.to_lowercase()).as_deref(), Some(code.as_str()));
        assert_eq!(normalize_invite(&code.replace('-', " ")).as_deref(), Some(code.as_str()));
        assert_eq!(normalize_invite(&code.replace('-', "")).as_deref(), Some(code.as_str()));
        assert_eq!(normalize_invite(" o0il-1111-0000-OOOO ").as_deref(), Some("0011-1111-0000-0000"));
    }

    #[test]
    fn what_cant_be_a_code_is_refused() {
        assert_eq!(normalize_invite(""), None);
        assert_eq!(normalize_invite("0000-0000-0000"), None);
        assert_eq!(normalize_invite("0000-0000-0000-00000"), None);
        assert_eq!(normalize_invite("0000-0000-0000-000U"), None);
        assert_eq!(normalize_invite("0000-0000-0000-000É"), None);
        assert_eq!(normalize_invite("0000_0000_0000_0000"), None);
    }
}
