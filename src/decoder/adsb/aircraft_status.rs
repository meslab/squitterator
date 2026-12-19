use crate::range_value;

/// Decodes the emergency / priority state from an ME 28 (TC 28) subtype 1
/// message (DO-260B "Aircraft Status", BDS 6,1 subtype 1).
///
/// The 3-bit emergency state field occupies message bits 41-43.
pub(crate) fn emergency_state(message: &[u32]) -> Option<u32> {
    range_value(message, 41, 43)
}

/// Decodes the identity code (squawk) from an ME 28 (TC 28) subtype 1
/// message (DO-260B "Aircraft Status", BDS 6,1 subtype 1).
///
/// The 13-bit identity code occupies message bits 44-56 and is converted to
/// the decimal squawk representation used by `Plane::squawk`.
pub(crate) fn identity_squawk(message: &[u32]) -> Option<u32> {
    range_value(message, 44, 56).map(idcode_to_squawk)
}

/// Converts a 13-bit Mode S identity code to a decimal squawk value.
///
/// The identity code is arranged MSB-first as
/// `C1 A1 C2 A2 C4 A4 X B1 D1 B2 D2 B4 D4`. Each octal digit is formed from
/// three interleaved pulse bits (digit A = `A4 A2 A1`, etc.) and the four
/// octal digits are then read as a decimal number, matching the representation
/// produced by `adsb::squawk` for Mode A codes. The X bit (position 6) is
/// reserved and ignored.
///
/// Mirrors pyModeS `idcode_to_squawk`; for example `0x0808` decodes to `1200`.
fn idcode_to_squawk(idcode: u32) -> u32 {
    // Bit positions in the 13-bit field, MSB-first: C1=0 A1=1 C2=2 A2=3
    // C4=4 A4=5 X=6 B1=7 D1=8 B2=9 D2=10 B4=11 D4=12.
    let bit = |pos: u32| (idcode >> (12 - pos)) & 1;
    let a = (bit(5) << 2) | (bit(3) << 1) | bit(1); // A4 A2 A1
    let b = (bit(11) << 2) | (bit(9) << 1) | bit(7); // B4 B2 B1
    let c = (bit(4) << 2) | (bit(2) << 1) | bit(0); // C4 C2 C1
    let d = (bit(12) << 2) | (bit(10) << 1) | bit(8); // D4 D2 D1
    a * 1000 + b * 100 + c * 10 + d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder;

    /// Builds a 28-nibble message with the ME type/subtype in nibbles 8-9 and
    /// the 48-bit ME payload in nibbles 10-21. The payload is a pyModeS-style
    /// 56-bit integer (MSB = TC bit 0 = message bit 33); only its low 48 bits
    /// (message bits 41-88) land in the message, the rest is covered by the
    /// type/subtype nibbles. No CRC is needed because the extractors read bit
    /// positions directly.
    fn message(payload: u64) -> Vec<u32> {
        let mut message = vec![0u32; 28];
        for k in 0..14 {
            message[8 + k] = ((payload >> (52 - 4 * k)) & 0xF) as u32;
        }
        message
    }

    /// Places `value` into the field whose least-significant bit sits at
    /// pyModeS MSB-first position `lsb` (0 = message bit 33), matching the
    /// pyModeS extraction idiom `(payload >> (55 - lsb)) & mask`.
    fn put(payload: &mut u64, lsb: u32, value: u64) {
        *payload |= value << (55 - lsb);
    }

    #[test]
    fn test_idcode_to_squawk() {
        // pyModeS reference vector.
        assert_eq!(idcode_to_squawk(0x0808), 1200);
        // All-zero identity decodes to 0000.
        assert_eq!(idcode_to_squawk(0x0000), 0);
        // A1 set (position 1) makes digit A = 1 -> 1000.
        assert_eq!(idcode_to_squawk(1 << (12 - 1)), 1000);
        // D4 D2 D1 set (positions 12, 10, 8) make digit D = 7 -> 0007.
        assert_eq!(
            idcode_to_squawk((1 << (12 - 12)) | (1 << (12 - 10)) | (1 << (12 - 8))),
            7
        );
    }

    #[test]
    fn test_identity_squawk() {
        // Identity code 0x0808 -> squawk 1200. The 13-bit field lives in
        // message bits 44-56, i.e. payload positions 11-23 (LSB at 23).
        let mut payload = 0u64;
        put(&mut payload, 23, 0x0808);
        assert_eq!(identity_squawk(&message(payload)), Some(1200));
    }

    #[test]
    fn test_emergency_state() {
        // Emergency state occupies payload positions 8-10 (message bits
        // 41-43), LSB at position 10.
        let mut payload = 0u64;
        put(&mut payload, 10, 5);
        assert_eq!(emergency_state(&message(payload)), Some(5));

        let mut payload = 0u64;
        put(&mut payload, 10, 0);
        assert_eq!(emergency_state(&message(payload)), Some(0));
    }

    #[test]
    fn test_real_capture_me28_subtype1() {
        // Real DF17 capture (ICAO 34520A): no emergency (state 0) and an
        // identity code decoding to squawk 5334.
        let squitter = "8D34520AE11CA9000000002C8D18";
        let msg = decoder::get_message(squitter).expect("real capture must decode");
        assert_eq!(emergency_state(&msg), Some(0));
        assert_eq!(identity_squawk(&msg), Some(5334));
    }
}
