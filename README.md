# SQUITTERATOR

**A live ADS-B / Mode S decoder for the terminal.**

Squitterator reads 1090 MHz Extended Squitter and Mode S downlink frames — from a
capture file or a live TCP feed — decodes them, and renders a continuously updated
table of every aircraft it has heard. It is a Rust rewrite of the author's original
Perl-based ADS-B / Mode S decoder study from 2013.

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)

## Features

- **Decodes Mode S & ADS-B (1090ES).** Short squitters, Extended Squitter (DF 17/18)
  message types 1–31 — including the ES v2 Aircraft Status / Target State /
  Operational Status messages (TC 28/29/31) — through to Comm-B and ELM register
  downloads.
- **Rich field extraction.** ICAO 24-bit address, callsign, CPR position, pressure &
  GNSS altitude, ground speed and track, vertical rate, squawk, aircraft category,
  country & registration (from the ICAO address block), air temperature / wind, and
  more.
- **Live terminal table.** Aircraft are tracked, refreshed on an interval, sorted by
  the columns you pick, and aged out after a configurable timeout.
- **Distance from your receiver.** Set your observer position and each aircraft's
  great-circle distance (haversine) is computed and displayed.
- **Pass logging.** Record every aircraft pass to a SQLite database (`-S passes.db`):
  one row per pass with its first and last fix — position, altitudes, speeds, weather
  and more. A pass ends after 15 minutes without a sighting.
- **File or live feed.** Decode a capture file (exits at EOF) or stream from a TCP
  source, reconnecting automatically every 5 s.
- **Inspection tools.** Count squitters per downlink format, filter to specific DFs,
  and dump decoded downlinks or raw frames to a log.

## Requirements

- **Rust 1.85 or newer** — the crate uses edition 2024. Install via
  [rustup](https://www.rust-lang.org/tools/install).
- A terminal with ANSI alternate-screen support (Linux / macOS).

## Installation

Build and install from source:

```sh
git clone https://github.com/meslab/squitterator.git
cd squitterator
make install        # release build, strips the binary, copies it to ~/.local/bin
```

Or just build it:

```sh
make release        # cargo build -r, then strip
# binary lands at target/release/squitterator
```

> `make release` / `make install` run `cargo update` first and, for `install`, copy
> the stripped binary to `~/.local/bin`. Make sure that directory is on your `PATH`.

## Usage

Stream from a live TCP feed:

```sh
squitterator -t <host>:<port>
```

Decode a capture file (the default source is `rec/squitters.txt`):

```sh
squitterator -s rec/squitters.txt
```

Handy variations:

```sh
squitterator -i Q -s rec/squitters.txt      # headless: decode without drawing the table
squitterator -c -s rec/squitters.txt        # count squitters by downlink format
squitterator -f 17 -s rec/squitters.txt     # process only DF17 (ADS-B) frames
squitterator -l errors.log -s rec/raw1.txt  # write log/error output to a file
squitterator -O "53.3498,-6.2603" -t <host>:<port>   # set your receiver position
squitterator -S passes.db -t <host>:<port>           # record passes to a SQLite database
```

Run `squitterator -h` for the full, up-to-date help.

### Command-line options

| Flag | Long | Description | Default |
| --- | --- | --- | --- |
| `-c` | `--count-df` | Count squitters by downlink format and print a summary line. | off |
| `-i` | `--display-info` | Columns to show: `a` angles, `A` altitude, `s` speed, `e` extra info, `w` weather, `Q` quiet (no table). | `aAews` |
| `-D` | `--downlink-log` | Write decoded downlink data to `FILE`. | — |
| `-l` | `--error-log` | Write log/error output to `FILE`. Enables logging (see note). | — |
| `-f` | `--filter` | Process only the given DF(s), e.g. `-f 17 -f 4`. Repeatable. | all DFs |
| `-F` | `--format` | *Reserved — currently a no-op.* | — |
| `-M` | `--log-messages` | Log raw lines for the given DF(s) to the error log. Requires `-l`. | — |
| `-o` | `--order-by` | Sort key: `s` squawk, `a`/`A` altitude, `c`/`C` category, `N`/`S`/`E`/`W` location, `v`/`V` vertical rate. | `sA` |
| `-O` | `--observer-coord` | Receiver position `"lat, lon"` used for distance calculations. | `52.664…, -8.622…` (Ireland) |
| `-R` | `--relaxed` | Relax the EHS capability check for BDS 4.0 / 5.0 / 6.0. | off |
| `-S` | `--sqlite-log` | Record passes to a SQLite `FILE` (see [Pass log](#pass-log)). | — |
| `-s` | `--source` | Input file of hex squitters (mutually exclusive with `-t`). | `rec/squitters.txt` |
| `-t` | `--tcp` | Connect to a TCP squitter feed; reconnects every 5 s (mutually exclusive with `-s`). | — |
| `-u` | `--update` | Table refresh interval, in seconds. | `3` |
| `-d` | `--delete-after` | Drop aircraft unseen for this many seconds. | `60` |
| `-U` | `--use-update-method` | Decode every aircraft directly from its frame (`Plane::update`) instead of via the downlink path. | off |
| `-h` | `--help` | Print help. | |
| `-V` | `--version` | Print version. | |

> **Logging note.** Logging is off unless you pass `-l/--error-log FILE`; output goes
> to that file, not stderr, so setting `RUST_LOG` alone has no effect. `-M` only has
> an effect when combined with `-l`.

## Pass log

`-S/--sqlite-log FILE` opens (or creates) a SQLite database and records every aircraft
the decoder sees. A **pass** is one continuous contact: sightings within 15 minutes of
each other extend the same pass, while a gap of 15 minutes or more starts a new one.
Passes also continue across restarts as long as the gap allows.

The schema (managed by migrations via `PRAGMA user_version`; existing databases are
upgraded in place, and one written by a newer squitterator is refused):

| Table | Contents |
| --- | --- |
| `aircraft` | one row per ICAO 24-bit address |
| `passes` | start/end time of each pass (RFC 3339, UTC) |
| `pass_fixes` | the first (`role_id` 1) and last (`role_id` 2) fix of a pass |

Each fix stores the decoded position (lat/lon), barometric and GNSS altitude, vertical
rate, track and heading, ground speed, true/indicated airspeed, Mach number, air
temperature, wind speed/direction, humidity, pressure, turbulence and squawk.

Example — list every pass with its first fix:

```sh
sqlite3 passes.db "
  SELECT a.icao, p.started_at, p.ended_at, f.lat, f.lon
  FROM passes p
  JOIN aircraft a   ON a.icao  = p.icao
  JOIN pass_fixes f ON f.pass_id = p.id AND f.role_id = 1;"
```

## Input formats

Every input line is reduced to its hex digits and must be one of:

- **Raw 1090ES / Mode S frame** — 14 or 28 hex characters (7 or 14 bytes), e.g.
  `8D4CA8D658B5B292F26309998470`.
- **SBS-style line** — a `@`-prefixed, `;`-terminated record whose leading 12 hex
  characters (the timestamp) are stripped, leaving a 14- or 28-character frame, e.g.
  `@05DCF1CBB44BA8000A1FA35A11353FE4008EB46C;`.

Anything else is ignored. CRC-24 is validated for DF 11/17/18; the other DFs carry
address/parity fields, so a non-zero syndrome there is expected and is not rejected.

## Sample data

The `rec/` directory holds captures you can point the decoder at:

| File | Notes |
| --- | --- |
| `rec/squitters.txt` | Default source — a large capture of raw 28-char frames. |
| `rec/raw1.txt`, `rec/raw2.txt` | Mixed / raw captures. |
| `rec/raw3.txt` | SBS-style capture that includes ES v2 TC 28/29/31 frames. |
| `rec/sbs1.txt` | SBS-style `@…;` records. |
| `rec/sbs2.txt` | A telnet session captured from a network feeder. |
| `rec/df24.txt` | DF24 (Mode S ELM) sample. |
| `rec/ruler.txt` | A bit-position ruler for inspecting frame layout. |

## Development

```sh
make prep     # cargo test, then cargo fmt + cargo clippy
make lint     # cargo fmt + cargo clippy
make test     # cargo test
make run      # release build against rec/squitters.txt
```

Tests are inline `#[cfg(test)] mod tests` blocks (plus a few doctests); there is no
separate `tests/` directory. Continuous integration runs `make lint` then `make test`
on every push to a non-`main` branch (`.github/workflows/CI.yaml`).

## How it works

```
main
 └─ spawn_reader_thread              src/reader.rs
     └─ get_message                  clean + validate one hex line
         └─ get_downlink_format      determine the DF
             └─ DF::from_message     decode into DF::{Srt, Ext, Mds}
                 └─ Planes::update_aircraft
                     └─ Plane::update / Plane::update_from_downlink
```

A frame is represented as a `Vec<u32>` of hex nibbles, with bit positions 1-based and
MSB-first. Decoding lives under `src/decoder/` (`adsb/`, `bds/`, `ehs/`, `downlink/`,
`plane/`, `country/`, `meteo.rs`); the live table rendering is in `src/decoder/plane/`.
With `-S`, every updated aircraft is also handed to `PassLog` (`src/pass_log.rs`),
which records passes and fixes to SQLite.

For the full decoding details — DF routing, CRC rules, ME type coverage, ES v2 field
conversions, Comm-B/BDS registers — see [docs/decoding.md](docs/decoding.md).

## References

- [The 1090 Megahertz Riddle: A Guide to Decoding Mode S and ADS-B Signals](https://mode-s.org/decode/index.html)
- [FAA ADS-B Resources](https://www.faa.gov/air_traffic/technology/adsb/documents)
- DOI: [10.1109/TIT.1964.1053665](https://ieeexplore.ieee.org/document/1053665)
- MODE S DOWNLINK AIRCRAFT PARAMETERS IMPLEMENTATION AND OPERATIONS GUIDANCE DOCUMENT — Edition 1.0 — March 2019
- Working Paper 1090-WP30-18 as DRAFT Version 4.2 of DO-282B
- Guidelines for ICAO 24 Bits Addresses Assignment

## License

Released under the MIT License — see [LICENSE](LICENSE). Copyright (c) 2024 MES Lab.