mod from_ext;
mod from_mds;
mod from_srt;

use crate::decoder::{DF, Plane};
use chrono::Utc;

pub trait UpdateFromDownlink<T> {
    fn update_from_downlink(&mut self, dl: &T);
}

impl UpdateFromDownlink<DF> for Plane {
    fn update_from_downlink(&mut self, dl: &DF) {
        self.timestamp = Utc::now();
        if let Some(df) = match dl {
            DF::SRT(v) => v.df,
            DF::EXT(v) => v.df,
            DF::MDS(v) => v.df,
        } {
            self.last_df = df;
        }

        match dl {
            DF::SRT(v) => self.update_from_downlink(v),
            DF::EXT(v) => self.update_from_downlink(v),
            DF::MDS(v) => self.update_from_downlink(v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::{Downlink, get_downlink_format, get_message};
    use chrono::Duration;

    fn downlink(squitter: &str) -> DF {
        let message = get_message(squitter).expect("Failed to convert squitter");
        DF::from_message(&message).expect("Failed to build downlink")
    }

    #[test]
    fn test_update_from_downlink_refreshes_timestamp_and_df() {
        let mut plane = Plane::new();
        plane.icao = 0x40621D;
        plane.timestamp = Utc::now() - Duration::seconds(120);
        plane.last_df = 0;
        let old_timestamp = plane.timestamp;

        plane.update_from_downlink(&downlink("8D40621D58C382D690C8AC2863A7"));

        assert!(plane.timestamp > old_timestamp);
        assert!((Utc::now() - plane.timestamp).num_seconds() < 5);
        assert_eq!(plane.last_df, 17);
    }

    #[test]
    fn test_df18_me19_subtype1_track_paths_agree() {
        // DF18, ME 19 subtype 1 (airborne position with air-ground referenced
        // track and ground speed). The default update_from_downlink path and
        // the -U direct-update path must decode the same values.
        // ME payload: dir_west = 0, speed_west = 101 kt (bits 47-56),
        // dir_south = 0, speed_south = 141 kt (bits 58-67), giving a track
        // of 35 degrees and a groundspeed of 172 kt.
        let squitter = "9040621D99006511A000000635AC";
        let message = get_message(squitter).expect("Failed to convert squitter");
        let downlink = DF::from_message(&message).expect("Failed to build downlink");

        let mut via_downlink = Plane::new();
        via_downlink.icao = 0x40621D;
        via_downlink.update_from_downlink(&downlink);

        let mut via_update = Plane::new();
        via_update.icao = 0x40621D;
        via_update.update(&message, 18, false);

        assert_eq!(via_downlink.track, via_update.track);
        assert_eq!(via_downlink.grspeed, via_update.grspeed);
        assert_eq!(via_update.track, Some(35));
        assert_eq!(via_update.grspeed, Some(172));
    }

    /// Builds both Plane update paths from a squitter and returns them as
    /// `(via_downlink, via_update)`. The DF handed to the direct-update path
    /// is derived from the frame, mirroring the production pipeline.
    fn both_paths(squitter: &str) -> (Plane, Plane) {
        let message = get_message(squitter).expect("Failed to convert squitter");
        let df = get_downlink_format(&message).expect("Failed to get DF");
        let downlink = DF::from_message(&message).expect("Failed to build downlink");

        let mut via_downlink = Plane::new();
        via_downlink.icao = 0x40621D;
        via_downlink.update_from_downlink(&downlink);

        let mut via_update = Plane::new();
        via_update.icao = 0x40621D;
        via_update.update(&message, df, false);

        (via_downlink, via_update)
    }

    #[test]
    fn test_df18_me28_subtype1_paths_agree() {
        // DF18, ME 28 subtype 1: emergency state 5, identity 0x0808 -> 1200.
        let (via_downlink, via_update) = both_paths("9040621DE1A80800000000A13FF8");

        assert_eq!(via_downlink.emergency_state, via_update.emergency_state);
        assert_eq!(via_downlink.squawk, via_update.squawk);
        assert_eq!(via_update.emergency_state, Some(5));
        assert_eq!(via_update.squawk, Some(1200));
    }

    #[test]
    fn test_df18_me29_paths_agree() {
        // DF18, ME 29: selected altitude 23104 ft (FMS), baro 1208 mbar,
        // selected heading 180 degrees.
        let (via_downlink, via_update) = both_paths("9040621DE8AD3FFE000000812247");

        assert_eq!(via_downlink.selected_altitude, via_update.selected_altitude);
        assert_eq!(
            via_downlink.target_altitude_source,
            via_update.target_altitude_source
        );
        assert_eq!(
            via_downlink.barometric_pressure_setting,
            via_update.barometric_pressure_setting
        );
        assert_eq!(via_downlink.selected_heading, via_update.selected_heading);
        assert_eq!(via_update.selected_altitude, Some(23104));
        assert_eq!(via_update.target_altitude_source, '\u{2082}');
        assert_eq!(via_update.barometric_pressure_setting, Some(1208));
        assert_eq!(via_update.selected_heading, Some(180));
    }

    #[test]
    fn test_df18_me31_paths_agree() {
        // DF18, ME 31 subtype 0 (airborne), version 2: CC 0x1234,
        // OM 0x5678, NAC_p 9, NIC_baro 1.
        let (via_downlink, via_update) = both_paths("9040621DF8123456784908FE006D");

        assert_eq!(via_downlink.adsb_version, via_update.adsb_version);
        assert_eq!(
            via_downlink.communication_capability,
            via_update.communication_capability
        );
        assert_eq!(via_downlink.operational_mode, via_update.operational_mode);
        assert_eq!(via_downlink.nacp, via_update.nacp);
        assert_eq!(via_downlink.nic_baro, via_update.nic_baro);
        assert_eq!(via_update.adsb_version, Some(2));
        assert_eq!(via_update.communication_capability, Some(0x1234));
        assert_eq!(via_update.operational_mode, Some(0x5678));
        assert_eq!(via_update.nacp, Some(9));
        assert_eq!(via_update.nic_baro, Some(1));
    }

    #[test]
    fn test_real_capture_df17_me29_paths_agree() {
        // Real DF17 capture (ICAO 394A0C): MCP/FCU-selected altitude
        // 35008 ft, 1012 mbar, selected heading 298 degrees.
        let (via_downlink, via_update) = both_paths("8D394A0CEA44785F513C08CD2E37");

        assert_eq!(via_downlink.selected_altitude, via_update.selected_altitude);
        assert_eq!(
            via_downlink.target_altitude_source,
            via_update.target_altitude_source
        );
        assert_eq!(
            via_downlink.barometric_pressure_setting,
            via_update.barometric_pressure_setting
        );
        assert_eq!(via_downlink.selected_heading, via_update.selected_heading);
        assert_eq!(via_update.selected_altitude, Some(35008));
        assert_eq!(via_update.target_altitude_source, '\u{2081}');
        assert_eq!(via_update.barometric_pressure_setting, Some(1012));
        assert_eq!(via_update.selected_heading, Some(298));
    }

    #[test]
    fn test_real_capture_df17_me31_paths_agree() {
        // Real DF17 capture (ICAO 34520A, ADS-B version 2): CC 0x2300,
        // OM 0x0200, NAC_p 10, NIC_baro 1.
        let (via_downlink, via_update) = both_paths("8D34520AF8230002004AB8FE6A3E");

        assert_eq!(via_downlink.adsb_version, via_update.adsb_version);
        assert_eq!(
            via_downlink.communication_capability,
            via_update.communication_capability
        );
        assert_eq!(via_downlink.operational_mode, via_update.operational_mode);
        assert_eq!(via_downlink.nacp, via_update.nacp);
        assert_eq!(via_downlink.nic_baro, via_update.nic_baro);
        assert_eq!(via_update.adsb_version, Some(2));
        assert_eq!(via_update.communication_capability, Some(0x2300));
        assert_eq!(via_update.operational_mode, Some(0x200));
        assert_eq!(via_update.nacp, Some(10));
        assert_eq!(via_update.nic_baro, Some(1));
    }
}
