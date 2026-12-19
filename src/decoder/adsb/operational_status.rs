use super::version;
use crate::decoder::get_message_type;
use crate::range_value;

/// ME 31 (TC 31): ADS-B Operational Status (DO-260B BDS 6,5).
///
/// Decodes the raw capability / mode code registers and the integrity fields.
/// The full version-aware sub-field breakdown of the capability and mode
/// registers (ACAS/CDTI/ARV/TS/TC for airborne, POE/1090ES/GRND/... for
/// surface) is not performed; the registers are exposed as raw 16-bit values.
#[derive(Debug, Default)]
pub struct OperationalStatus {
    /// Communication capability codes (16 raw bits, message bits 41-56).
    pub communication_capability: Option<u32>,
    /// Operational mode codes (16 raw bits, message bits 57-72).
    pub operational_mode: Option<u32>,
    /// NAC_p (4 bits, message bits 77-80).
    pub nacp: Option<u32>,
    /// NIC_baro (message bit 85). Only defined for the airborne subtype (0)
    /// and ADS-B version >= 1; `None` otherwise.
    pub nic_baro: Option<u32>,
}

/// Decodes the ME 31 (TC 31) Operational Status message.
///
/// Field layout (message bit positions, 1-based MSB-first):
/// - 41-56: communication capability (16 raw bits)
/// - 57-72: operational mode (16 raw bits)
/// - 73-75: ADS-B version (see `version`)
/// - 77-80: NAC_p (4 bits)
/// - 85: NIC_baro, gated on subtype == 0 && version >= 1
pub(crate) fn operational_status(message: &[u32]) -> OperationalStatus {
    let (_, subtype) = get_message_type(message);
    let communication_capability = range_value(message, 41, 56);
    let operational_mode = range_value(message, 57, 72);
    let nacp = range_value(message, 77, 80);
    // NIC_baro is only defined for the airborne subtype (0) and ADS-B
    // version >= 1; for other subtypes or version 0 the bit carries a
    // different meaning.
    let nic_baro = if subtype == 0 && version(message).unwrap_or(0) >= 1 {
        range_value(message, 85, 85)
    } else {
        None
    };

    OperationalStatus {
        communication_capability,
        operational_mode,
        nacp,
        nic_baro,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder;

    /// Builds a 28-nibble message from a pyModeS-style 56-bit payload
    /// (MSB = TC bit 0 = message bit 33). See `aircraft_status` tests.
    fn message(payload: u64) -> Vec<u32> {
        let mut message = vec![0u32; 28];
        for k in 0..14 {
            message[8 + k] = ((payload >> (52 - 4 * k)) & 0xF) as u32;
        }
        message
    }

    /// Places `value` into the field whose least-significant bit sits at
    /// pyModeS MSB-first position `lsb` (0 = message bit 33).
    fn put(payload: &mut u64, lsb: u32, value: u64) {
        *payload |= value << (55 - lsb);
    }

    #[test]
    fn test_capability_and_mode() {
        // CC bits 41-56 (payload positions 8-23), OM bits 57-72 (24-39).
        let mut payload = 0u64;
        put(&mut payload, 23, 0x1234);
        put(&mut payload, 39, 0x5678);
        let status = operational_status(&message(payload));
        assert_eq!(status.communication_capability, Some(0x1234));
        assert_eq!(status.operational_mode, Some(0x5678));
    }

    #[test]
    fn test_nacp() {
        // NAC_p bits 77-80 (payload positions 44-47).
        let mut payload = 0u64;
        put(&mut payload, 47, 9);
        assert_eq!(operational_status(&message(payload)).nacp, Some(9));
    }

    #[test]
    fn test_nic_baro_gating() {
        // Airborne (subtype 0) + version >= 1 -> NIC_baro decoded.
        let mut payload = 0u64;
        put(&mut payload, 7, 0); // subtype 0
        put(&mut payload, 42, 2); // version 2
        put(&mut payload, 52, 1); // NIC_baro bit 85
        assert_eq!(operational_status(&message(payload)).nic_baro, Some(1));

        // Version 0 -> NIC_baro not decoded.
        let mut payload = 0u64;
        put(&mut payload, 7, 0);
        put(&mut payload, 42, 0);
        put(&mut payload, 52, 1);
        assert_eq!(operational_status(&message(payload)).nic_baro, None);

        // Surface (subtype 1) -> NIC_baro not decoded.
        let mut payload = 0u64;
        put(&mut payload, 7, 1);
        put(&mut payload, 42, 2);
        put(&mut payload, 52, 1);
        assert_eq!(operational_status(&message(payload)).nic_baro, None);
    }

    #[test]
    fn test_real_capture_operational_status_v2() {
        // Real DF17 capture (ICAO 34520A, ADS-B version 2): CC 0x2300,
        // OM 0x0200, NAC_p 10, NIC_baro 1.
        let squitter = "8D34520AF8230002004AB8FE6A3E";
        let msg = decoder::get_message(squitter).expect("real capture must decode");
        let status = operational_status(&msg);
        assert_eq!(status.communication_capability, Some(0x2300));
        assert_eq!(status.operational_mode, Some(0x200));
        assert_eq!(status.nacp, Some(10));
        assert_eq!(status.nic_baro, Some(1));
    }

    #[test]
    fn test_real_capture_operational_status_v1() {
        // Real DF17 capture (ICAO 39BD21, ADS-B version 1): zeroed
        // capability and mode registers, NAC_p 8, NIC_baro 1 (version >= 1).
        let squitter = "8D39BD21F80000000028288385C2";
        let msg = decoder::get_message(squitter).expect("real capture must decode");
        let status = operational_status(&msg);
        assert_eq!(status.communication_capability, Some(0));
        assert_eq!(status.operational_mode, Some(0));
        assert_eq!(status.nacp, Some(8));
        assert_eq!(status.nic_baro, Some(1));
    }
}
