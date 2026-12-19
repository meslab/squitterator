# Decoding Reference

This document describes how Squitterator turns raw 1090 MHz frames into aircraft
state. It is a deep reference; for installation and day-to-day use see the
[README](../README.md).

Everything here is grounded in the source under `src/decoder/`. Bit positions are
**1-based and MSB-first** throughout, matching `rec/ruler.txt`.

## Contents

- [Frame representation](#frame-representation)
- [Input normalization](#input-normalization)
- [Downlink formats (DF)](#downlink-formats-df)
- [Integrity checking (CRC)](#integrity-checking-crc)
- [Extended squitter message types (DF 17/18)](#extended-squitter-message-types-df-1718)
- [ES v2 field conversions (TC 28/29/31)](#es-v2-field-conversions-tc-282931)
- [Mode S Comm-B (DF 20/21) and BDS registers](#mode-s-comm-b-df-2021-and-bds-registers)
- [Short squitters (DF 0–16)](#short-squitters-df-016)
- [Extracted fields](#extracted-fields)
- [Decode paths](#decode-paths)
- [Source map](#source-map)

## Frame representation

A decoded frame is a `Vec<u32>` of **hex nibbles** (`0..=15`) — not bytes. Nibble
`i` (0-based) carries bit positions `4i+1 … 4i+4`. The bit-extraction helpers live in
`src/decoder/utils/calc.rs` (`range_value`, `flag_and_range_value`,
`status_flag_and_range_value`); they cross nibble boundaries but panic on
out-of-range positions.

Frames are either **14 nibbles (56 bits)** or **28 nibbles (112 bits)**. The
112-bit layout is:

| Nibbles | Bits | Field |
| --- | --- | --- |
| 0–1 | 1–8 | DF (bits 1–5) · capability class / session id (bits 6–8) |
| 2–7 | 9–32 | ICAO 24-bit address |
| 8–9 | 33–40 | ME type (bits 33–37) · ME subtype (bits 38–40) |
| 10–21 | 41–88 | ME payload (48 bits) |
| 22–27 | 89–112 | Parity / CRC-24 |

Key extractors:

- **DF** — `get_downlink_format` = bits 1–5.
- **Capability / session id** — `get_capability` = nibble 1 & `0b0111` (bits 6–8).
  On DF 17 this is the ADS-B *capability class* (CA); on DF 18 the same bits are the
  *communication session id* and are used only to gate routing (see below).
- **ICAO** — `get_icao`, bits 9–32.
- **ME type / subtype** — `get_message_type` = `((message[8] << 1) | (message[9] >> 3),
  message[9] & 7)`, i.e. a 5-bit type and 3-bit subtype.

`rec/ruler.txt` is a printable bit-position ruler for eyeballing frame layout.

## Input normalization

`get_message` (`src/decoder/utils.rs`) is the gate every line passes through:

1. **`clean_squitter`** keeps only hex digits, then accepts either a 14/28-character
   raw frame, or a 26/40-character line whose **leading 12 hex characters** (the SBS
   timestamp) are stripped. Everything else is dropped.
2. **Length filter** — the result must be 14 or 28 nibbles.
3. **CRC gate** (`has_valid_crc`) — see [Integrity checking](#integrity-checking-crc).

## Downlink formats (DF)

`DF::from_message` (`src/decoder/downlink/dfs.rs`) routes each frame to one of three
downlink structs:

| DF | Routed to | What is decoded |
| --- | --- | --- |
| 0–3, 6–10, 12–16 | `Srt` | ICAO address only |
| 4 | `Srt` | ICAO + pressure altitude |
| 5 | `Srt` | ICAO + Mode A/C squawk |
| 11 | `Srt` | ICAO + capability class (CA) |
| 17 | `Ext` | Full ADS-B extended squitter (ME types 1–31) |
| 18 | `Ext` **or rejected** | See DF 18 note below |
| 20, 21 | `Mds` | Mode S Comm-B (BDS registers) |
| 19, 22–31 | *(ignored)* | `Srt::new()` — no field decoding, including DF 24 ELM |

**DF 18 note.** On DF 18 the bits 6–8 field is *not* the ADS-B capability class, so
the frame is decoded as an extended squitter only when that field carries a value
shaped like ADS-B: `CF ∈ {0, 1, 2, 5, 6}` (DO-260B marks CF 0/1/6 as ADS-B; 2/5 are
TIS-B/FTIS, accepted following dump1090's precedent). Any other value is rejected and
the reader drops the frame. This is covered by `test_df_18_routes_to_ext` and
`test_df_18_rejects_unsupported_cf` in `src/decoder/downlink.rs`.

## Integrity checking (CRC)

Two different checks exist, and it is important not to conflate them:

- **Frame admission (`has_valid_crc`)** uses the CRC-24 *syndrome* (`reminder`,
  generator polynomial `0xFFF409`). For the **pure-parity** DFs — **11, 17, 18** — a
  valid frame yields a syndrome of `0`, so these are the only DFs rejected on a bad
  CRC. The remaining DFs overlay the parity field with the transmitting address
  (the *AP* overlay: DF 0/4/5/16/20/21/24), so their syndrome equals the ICAO
  address and is **non-zero even for valid frames**. There is deliberately **no
  blanket CRC rejection** for those; adding one would discard good traffic.
- **Data CRC (`get_crc`)** extracts the parity as data: `crc56` for DF 0–15, `crc112`
  otherwise (both use polynomial `0xFFFA0480`).

```
DF 11/17/18  →  syndrome must be 0        (pure CRC parity)
DF 0/4/5/16/20/21/24  →  syndrome = ICAO  (AP overlay; not rejected)
```

## Extended squitter message types (DF 17/18)

`Plane::update_from_ext` dispatches on the 5-bit ME type. Undecoded types fall
through to a no-op.

| ME type | Subtype | Content | Fields populated |
| --- | --- | --- | --- |
| 1–4 | — | Aircraft identification & category | `ais` (callsign), `category` |
| 5–8 | — | Surface position (non-transparent) | `ground_movement`, `track`, CPR position |
| 9–18 | — | Airborne position | `altitude`, `surveillance_status`, CPR position |
| 19 | 0 | Airborne velocity (vertical) | `vrate`, `altitude_gnss` (from delta) |
| 19 | 1 | Airborne velocity (airborne) | `track`, `grspeed` (`track_source` ₁) |
| 19 | 2 | Airborne velocity (supersonic, 4 kt units) | `track`, `grspeed` (`track_source` ₂) |
| 19 | 3, 4 | Ground velocity | `heading` (`heading_source` ₃) |
| 20–22 | — | Airborne position (GNSS altitude) | `altitude_gnss`, `surveillance_status` |
| 23–27 | — | *(not decoded)* | — |
| 28 | 1 | ES v2 Aircraft Status — emergency | `emergency_state`, `squawk` |
| 28 | 2 | ES v2 Aircraft Status — ACAS threat | `threat_encounter` |
| 28 | other | *(not decoded)* | — |
| 29 | — | ES v2 Target State & Status | `selected_altitude`, `target_altitude_source`, `barometric_pressure_setting`, `selected_heading` |
| 30 | — | *(not decoded)* | — |
| 31 | — | ES v2 Aircraft Operational Status | `adsb_version`, `communication_capability`, `operational_mode`, `nacp`, `nic_baro` |

CPR position (ME 5–18) is decoded to global latitude/longitude in
`update_position.rs`; when an observer position is set (`-O`), the great-circle
(haversine) `distance_from_observer` is computed alongside it.

## ES v2 field conversions (TC 28/29/31)

The ES v2 decoders live in `src/decoder/adsb/{aircraft_status,target_state,operational_status}.rs`
and mirror pyModeS (BDS 6,1 / 6,2 / 6,5). Bit positions are message bits.

**TC 28 subtype 1 — Aircraft Status (emergency)**

| Field | Bits | Conversion |
| --- | --- | --- |
| `emergency_state` | 41–43 | raw 3-bit value |
| `squawk` | 44–56 | 13-bit identity code → decimal squawk (`C1 A1 C2 A2 C4 A4 X B1 D1 B2 D2 B4 D4`); X bit ignored. E.g. `0x0808` → `1200`. |

**TC 28 subtype 2 — ACAS threat encounter**

| Field | Bits | Conversion |
| --- | --- | --- |
| `threat_encounter` | 41 | single threat flag |

**TC 29 — Target State & Status**

| Field | Bits | Conversion |
| --- | --- | --- |
| `target_altitude_source` | 41 | `0` → MCP/FCU (`₁`), `1` → FMS (`₂`); only set when an altitude is present |
| `selected_altitude` | 42–52 | `(raw − 1) × 32` ft; `raw == 0` → N/A (`None`) |
| `barometric_pressure_setting` | 53–61 | `800 + (raw − 1) × 0.8` mbar (truncated); `raw == 0` → N/A |
| `selected_heading` | 62, 63–71 | gated on the status bit 62; value = `raw × 360 / 512` degrees |

**TC 31 — Aircraft Operational Status**

| Field | Bits | Conversion |
| --- | --- | --- |
| `communication_capability` | 41–56 | raw 16-bit register |
| `operational_mode` | 57–72 | raw 16-bit register |
| `adsb_version` | 73–75 | via `version()` |
| `nacp` | 77–80 | raw 4-bit NAC_p |
| `nic_baro` | 85 | only defined for the airborne subtype (`0`) **and** version ≥ 1; `None` otherwise |

The capability/mode registers are exposed as raw 16-bit values; the version-aware
sub-field breakdown (ACAS/CDTI/ARV/TS/TC, POE/1090ES/GRND, …) is not performed.

## Mode S Comm-B (DF 20/21) and BDS registers

DF 20/21 frames carry Comm-B replies. The BDS register is first probed explicitly by
`bds()`, then *inferred* by the `is_bds_*` matchers when the explicit probe is
inconclusive (`src/decoder/plane/from_squitter/from_mode_s.rs` and
`src/decoder/downlink/mode_s.rs`):

| Register | Fields populated |
| --- | --- |
| explicit `(2,0)` | `ais` (callsign) |
| explicit `(3,0)` | `threat_encounter` (ACAS) |
| BDS 1.7 | `capability` — declares which registers the aircraft supports |
| BDS 4.0 | `selected_altitude` (MCP/FMS), `barometric_pressure_setting`, `target_altitude_source` |
| BDS 4.4 | meteo: `temperature`, `wind`, `humidity`, `turbulence`, `pressure` |
| BDS 4.5 | `temperature` |
| BDS 5.0 | `roll_angle`, `track` (angle), `track_angle_rate`, `grspeed`, `true_airspeed` |
| BDS 6.0 | `heading` (magnetic), `indicated_airspeed`, `mach_number`, `vrate` (barometric `₆` or inertial `₁`) |

**Capability gating.** BDS 4.0 / 5.0 / 6.0 are only decoded when the aircraft's
capability class (learned from a BDS 1.7 message) marks them as supported — unless
`-R/--relaxed` is given, which bypasses the gate. Preserve this gate when extending
the decoder.

## Short squitters (DF 0–16)

The `Srt` struct (`src/decoder/downlink/short.rs`) handles 56-bit frames. It always
records the DF and ICAO address, and additionally decodes:

- **DF 4** → `altitude`
- **DF 5** → `squawk` (Mode A/C)
- **DF 11** → `capability` (CA)

All other DF 0–16 values contribute the ICAO address only.

## Extracted fields

State is accumulated on `Plane` (`src/decoder/plane.rs`). Grouped by purpose:

- **Identity** — `icao`, `reg` (country/registration from the ICAO address block),
  `ais` (callsign), `capability`, `category`, `squawk`.
- **Position** — `lat`, `lon` (from CPR), `cpr_lat/lon/time`, `distance_from_observer`.
- **Altitude** — `altitude`, `altitude_gnss`, `altitude_source`, `selected_altitude`,
  `barometric_pressure_setting`, `target_altitude_source`.
- **Velocity** — `grspeed`, `true_airspeed`, `indicated_airspeed`, `mach_number`,
  `ground_movement`, `vrate`, `vrate_source`.
- **Guidance** — `track`, `track_source`, `heading`, `heading_source`, `roll_angle`,
  `turn`, `track_angle_rate`.
- **Environment** — `temperature`, `wind`, `turbulence`, `humidity`, `pressure`.
- **ES v2 status** — `emergency_state`, `threat_encounter`, `adsb_version`,
  `communication_capability`, `operational_mode`, `nacp`, `nic_baro`,
  `selected_heading`.
- **Bookkeeping** — `timestamp`, `position_timestamp`, `track_timestamp`,
  `heading_timestamp`, `bds_5_0_timestamp`, `last_type_code`, `last_df`.

The `Ext` and `Mds` structs (`src/decoder/downlink/extended/ext.rs`,
`src/decoder/downlink/mode_s.rs`) are the intermediate per-frame representations that
feed `Plane`; `-D/--downlink-log` writes their `Display` output.

## Decode paths

There are two code paths that populate a `Plane`, and they are kept in sync:

- **`Plane::update`** (`src/decoder/plane/from_squitter.rs`) decodes **directly from
  the frame**. Used for existing aircraft with DF ≥ 20, and for every aircraft when
  `-U/--use-update-method` is set.
- **`Plane::update_from_downlink`** (`src/decoder/plane/from_downlink.rs`) decodes
  from the `DF::{Srt, Ext, Mds}` struct. Used for existing aircraft with DF < 20 and
  for every newly-seen aircraft.

Adding a displayed field usually means touching the bit decoder (`adsb/`, `ehs/`,
`bds/`, `meteo.rs`), **both** plane update modules, the relevant downlink struct(s),
and the display (`plane/simple_display.rs`, `plane/header.rs`).

## Source map

| Path | Responsibility |
| --- | --- |
| `src/decoder/adsb/` | Field decoders: position (CPR), altitude, velocity, squawk, surveillance status, version, country, AIS |
| `src/decoder/adsb/{aircraft_status,target_state,operational_status}.rs` | ES v2 ME 28/29/31 |
| `src/decoder/bds/` | Comm-B BDS registers (1.7, 4.0, 4.4, 4.5, 5.0, 6.0) |
| `src/decoder/ehs/` | ES v2 / BDS handling via the EHS layer |
| `src/decoder/downlink/` | DF routing (`dfs.rs`) and the `Srt` / `Ext` / `Mds` structs |
| `src/decoder/plane/` | `Plane` state, the two update paths, and terminal display |
| `src/decoder/country/` | Hand-maintained ICAO prefix table → registration lookups |
| `src/decoder/meteo.rs` | Meteorological decoding |
| `src/decoder/utils/` | Bit extraction (`calc.rs`), CRC (`crc.rs`), input formatting (`format.rs`), MA/ME codes |
| `src/reader.rs` | Reader thread: file/TCP input, DF dispatch, refresh, cleanup |