use crate::range_value;

/// ME 29 (TC 29): ADS-B Target State and Status (DO-260B BDS 6,2).
///
/// Decodes the selected-altitude / barometric-setting / selected-heading
/// fields. The supplementary integrity fields (NAC_p, NIC_baro, SIL) and the
/// autopilot / nav mode-status flags are not decoded.
#[derive(Debug, Default)]
pub struct TargetState {
    /// Selected altitude in feet; `None` when the field is N/A (raw = 0).
    pub selected_altitude: Option<u32>,
    /// Source of the selected altitude: `'₁'` = MCP/FCU, `'₂'` = FMS.
    /// Only set when an altitude is present.
    pub target_altitude_source: Option<char>,
    /// Barometric pressure setting in whole mbar; `None` when N/A (raw = 0).
    pub barometric_pressure_setting: Option<u32>,
    /// Selected heading in degrees; `None` when the heading status bit is
    /// clear.
    pub selected_heading: Option<u32>,
}

/// Decodes the ME 29 (TC 29) Target State and Status message.
///
/// Field layout (message bit positions, 1-based MSB-first):
/// - 41: selected altitude source (0 = MCP/FCU, 1 = FMS)
/// - 42-52: selected altitude (11 bits; 0 = N/A; `(raw - 1) * 32` ft)
/// - 53-61: barometric pressure setting (9 bits; 0 = N/A; `800 + (raw - 1) *
///   0.8` mbar, truncated to whole mbar)
/// - 62: selected heading status (gates the heading value)
/// - 63-71: selected heading (9 bits; `raw * 360 / 512` degrees)
pub(crate) fn target_state(message: &[u32]) -> TargetState {
    let alt_source = range_value(message, 41, 41);
    let alt_raw = range_value(message, 42, 52);
    let baro_raw = range_value(message, 53, 61);
    let hdg_status = range_value(message, 62, 62);
    let hdg_raw = range_value(message, 63, 71);

    let selected_altitude = alt_raw.filter(|&raw| raw != 0).map(|raw| (raw - 1) * 32);
    let target_altitude_source = selected_altitude.map(|_| match alt_source {
        Some(1) => '\u{2082}',
        _ => '\u{2081}',
    });
    let barometric_pressure_setting = baro_raw
        .filter(|&raw| raw != 0)
        .map(|raw| 800 + (raw - 1) * 8 / 10);
    let selected_heading = match (hdg_status, hdg_raw) {
        (Some(1), Some(raw)) => Some(raw * 360 / 512),
        _ => None,
    };

    TargetState {
        selected_altitude,
        target_altitude_source,
        barometric_pressure_setting,
        selected_heading,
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
    fn test_selected_altitude() {
        // alt_raw = 723 (bits 9-19) -> (723 - 1) * 32 = 23104 ft.
        let mut payload = 0u64;
        put(&mut payload, 19, 723);
        assert_eq!(
            target_state(&message(payload)).selected_altitude,
            Some(23104)
        );
    }

    #[test]
    fn test_selected_altitude_na() {
        // alt_raw = 0 means N/A.
        let payload = 0u64;
        assert_eq!(target_state(&message(payload)).selected_altitude, None);
    }

    #[test]
    fn test_target_altitude_source() {
        // Source bit 8: 0 = MCP/FCU ('₁'), 1 = FMS ('₂'). Only meaningful
        // when an altitude is present.
        let mut payload = 0u64;
        put(&mut payload, 19, 723);
        assert_eq!(
            target_state(&message(payload)).target_altitude_source,
            Some('\u{2081}')
        );

        let mut payload = 0u64;
        put(&mut payload, 19, 723);
        put(&mut payload, 8, 1);
        assert_eq!(
            target_state(&message(payload)).target_altitude_source,
            Some('\u{2082}')
        );

        // N/A altitude -> no source.
        let payload = 0u64;
        assert_eq!(target_state(&message(payload)).target_altitude_source, None);
    }

    #[test]
    fn test_barometric_pressure_setting() {
        // baro_raw = 1 (bits 20-28) -> 800 mbar.
        let mut payload = 0u64;
        put(&mut payload, 28, 1);
        assert_eq!(
            target_state(&message(payload)).barometric_pressure_setting,
            Some(800)
        );

        // baro_raw = 511 -> 800 + 510 * 0.8 = 1208 mbar.
        let mut payload = 0u64;
        put(&mut payload, 28, 511);
        assert_eq!(
            target_state(&message(payload)).barometric_pressure_setting,
            Some(1208)
        );

        // baro_raw = 0 means N/A.
        let payload = 0u64;
        assert_eq!(
            target_state(&message(payload)).barometric_pressure_setting,
            None
        );
    }

    #[test]
    fn test_selected_heading() {
        // Heading status bit 29 gates the value; hdg_raw = 256 (bits 30-38)
        // -> 256 * 360 / 512 = 180 degrees.
        let mut payload = 0u64;
        put(&mut payload, 29, 1);
        put(&mut payload, 38, 256);
        assert_eq!(target_state(&message(payload)).selected_heading, Some(180));

        // Status bit clear -> None even with a non-zero raw value.
        let mut payload = 0u64;
        put(&mut payload, 38, 256);
        assert_eq!(target_state(&message(payload)).selected_heading, None);
    }

    #[test]
    fn test_real_capture_target_state() {
        // Real DF17 capture (ICAO 394A0C): MCP/FCU-selected altitude
        // 35008 ft, 1012 mbar, selected heading 298 degrees.
        let squitter = "8D394A0CEA44785F513C08CD2E37";
        let msg = decoder::get_message(squitter).expect("real capture must decode");
        let state = target_state(&msg);
        assert_eq!(state.selected_altitude, Some(35008));
        assert_eq!(state.target_altitude_source, Some('\u{2081}'));
        assert_eq!(state.barometric_pressure_setting, Some(1012));
        assert_eq!(state.selected_heading, Some(298));
    }

    #[test]
    fn test_real_capture_target_state_altitude_na() {
        // Real DF17 capture (ICAO A9FA5C): altitude field N/A (raw = 0),
        // baro 802 mbar, selected heading 135 degrees.
        let squitter = "8DA9FA5CE80000258138005D0362";
        let msg = decoder::get_message(squitter).expect("real capture must decode");
        let state = target_state(&msg);
        assert_eq!(state.selected_altitude, None);
        assert_eq!(state.target_altitude_source, None);
        assert_eq!(state.barometric_pressure_setting, Some(802));
        assert_eq!(state.selected_heading, Some(135));
    }
}
