mod dfs;
mod extended;
mod mode_s;
mod short;

pub use dfs::*;
pub(crate) use extended::*;
pub(crate) use mode_s::*;
pub(crate) use short::*;

use crate::range_value;

/// Retrieves the Downlink Format (DF) from a message.
///
/// # Arguments
///
/// * `message` - The message to extract the DF from.
///
/// # Returns
///
/// The Downlink Format (DF) value.
/// # Examples
///
/// ```
/// use squitterator::{get_message, get_downlink_format};
/// let squitter = "8D40621D58C382D690C8AC2863A7";
/// if let Some(message) = get_message(squitter) {
///     if let Some(df) = get_downlink_format(&message) {
///         assert_eq!(df, 17);
///     }
/// }
/// ```
pub fn get_downlink_format(message: &[u32]) -> Option<u32> {
    range_value(message, 1, 5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::{get_message, reminder};

    #[test]
    fn test_df_17() {
        let squitter = "8D40621D58C382D690C8AC2863A7";
        if let Some(message) = get_message(squitter) {
            let result = get_downlink_format(&message).unwrap_or(0);
            assert_eq!(result, 17);
        }
    }

    #[test]
    fn test_df_21() {
        let squitter = "A8281200200464B3CF7820CD194C";
        if let Some(message) = get_message(squitter) {
            let result = get_downlink_format(&message).unwrap_or(0);
            assert_eq!(result, 21);
        }
    }

    #[test]
    fn test_df_20() {
        let squitter = "A020100A10020A80F000004F24AF";
        if let Some(message) = get_message(squitter) {
            let result = get_downlink_format(&message).unwrap_or(0);
            assert_eq!(result, 20);
        }
    }

    /// Builds a syntactically valid DF18 frame and returns it as a squitter
    /// string.
    ///
    /// Layout (1-based bit positions, MSB first): nibbles 0-1 hold DF 10010
    /// and the Communication Session ID in bits 6-8, nibbles 2-7 the ICAO
    /// address, nibbles 8-9 the ME type and subtype, nibbles 10-21 the
    /// 48-bit ME payload and nibbles 22-27 the CRC-24 parity.
    fn df18_squitter(cf: u32, icao: u32, me_type: u32, subtype: u32, data: [u32; 12]) -> String {
        let mut nibbles = vec![9, cf];
        nibbles.extend((0..=20).rev().step_by(4).map(|shift| (icao >> shift) & 0xF));
        nibbles.push(me_type >> 1);
        nibbles.push(((me_type & 1) << 3) | subtype);
        nibbles.extend_from_slice(&data);
        nibbles.extend(std::iter::repeat(0).take(6));

        let syndrome = reminder(&nibbles);
        for (i, nibble) in nibbles.iter_mut().enumerate().skip(22) {
            *nibble = (syndrome >> (20 - 4 * (i - 22))) & 0xF;
        }

        nibbles.iter().map(|n| format!("{:X}", n)).collect()
    }

    #[test]
    fn test_df_18_routes_to_ext() {
        for cf in [0, 1, 2, 5, 6] {
            let squitter = df18_squitter(cf, 0x40621D, 11, 0, [0; 12]);
            let message = get_message(&squitter).expect("DF18 frame must pass the CRC check");
            match DF::from_message(&message) {
                Ok(DF::EXT(ext)) => {
                    assert_eq!(ext.df, Some(18), "CF: {}", cf);
                    assert_eq!(ext.icao, Some(0x40621D), "CF: {}", cf);
                    assert_eq!(ext.message_type, (11, 0), "CF: {}", cf);
                    assert_eq!(
                        ext.capability, 0,
                        "CF {} must not be read as capability",
                        cf
                    );
                }
                other => panic!("CF {} must route to DF::EXT, got {:?}", cf, other),
            }
        }
    }

    #[test]
    fn test_df_18_rejects_unsupported_cf() {
        for cf in [3, 4, 7] {
            let squitter = df18_squitter(cf, 0x40621D, 11, 0, [0; 12]);
            let message = get_message(&squitter).expect("DF18 frame must pass the CRC check");
            assert!(
                DF::from_message(&message).is_err(),
                "CF {} must be rejected",
                cf
            );
        }
    }

    /// Extracts the `Ext` downlink from a DF18 squitter, panicking if the
    /// frame does not decode or does not route to `DF::EXT`.
    fn df18_ext(squitter: &str) -> crate::decoder::Ext {
        let message = get_message(squitter).expect("DF18 frame must pass the CRC check");
        match DF::from_message(&message) {
            Ok(DF::EXT(ext)) => ext,
            other => panic!("must route to DF::EXT, got {:?}", other),
        }
    }

    #[test]
    fn test_df18_me28_subtype1_emergency_and_identity() {
        // ME 28 subtype 1: emergency state 5 (bits 41-43), identity code
        // 0x0808 (bits 44-56) -> squawk 1200.
        let ext = df18_ext(&df18_squitter(
            0,
            0x40621D,
            28,
            1,
            [0xA, 0x8, 0x0, 0x8, 0, 0, 0, 0, 0, 0, 0, 0],
        ));
        assert_eq!(ext.message_type, (28, 1));
        assert_eq!(ext.emergency_state, Some(5));
        assert_eq!(ext.squawk, Some(1200));
    }

    #[test]
    fn test_df18_me28_subtype2_threat_encounter() {
        // ME 28 subtype 2: single ACAS threat encounter (message bit 41).
        let ext = df18_ext(&df18_squitter(
            0,
            0x40621D,
            28,
            2,
            [0x8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ));
        assert_eq!(ext.message_type, (28, 2));
        assert_eq!(ext.threat_encounter, Some('\u{2071}'));
    }

    #[test]
    fn test_df18_me29_target_state() {
        // ME 29: altitude source FMS (bit 41), raw altitude 723, raw baro
        // 511, heading status set (bit 62), raw heading 256.
        let ext = df18_ext(&df18_squitter(
            0,
            0x40621D,
            29,
            0,
            [0xA, 0xD, 0x3, 0xF, 0xF, 0xE, 0, 0, 0, 0, 0, 0],
        ));
        assert_eq!(ext.message_type, (29, 0));
        assert_eq!(ext.selected_altitude, Some(23104));
        assert_eq!(ext.target_altitude_source, Some('\u{2082}'));
        assert_eq!(ext.barometric_pressure_setting, Some(1208));
        assert_eq!(ext.selected_heading, Some(180));
    }

    #[test]
    fn test_df18_me31_operational_status() {
        // ME 31 subtype 0 (airborne), version 2: CC 0x1234, OM 0x5678,
        // NAC_p 9, NIC_baro 1.
        let ext = df18_ext(&df18_squitter(
            0,
            0x40621D,
            31,
            0,
            [0x1, 0x2, 0x3, 0x4, 0x5, 0x6, 0x7, 0x8, 0x4, 0x9, 0x0, 0x8],
        ));
        assert_eq!(ext.message_type, (31, 0));
        assert_eq!(ext.adsb_version, Some(2));
        assert_eq!(ext.communication_capability, Some(0x1234));
        assert_eq!(ext.operational_mode, Some(0x5678));
        assert_eq!(ext.nacp, Some(9));
        assert_eq!(ext.nic_baro, Some(1));
    }
}
