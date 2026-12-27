# Coomera SDR

A local software-defined radio with a Rust/Axum backend and a Vite/React frontend
using Tailwind CSS and shadcn/ui. It has three browser modules:

- **Flight** — 1,090 MHz ADS-B (Automatic Dependent Surveillance–Broadcast)
  decoding, radar and aircraft table
- **Radio** — tuner, live browser audio and the searchable frequency directory
- **Spectrum** — live FFT spectrum and waterfall with click-to-tune

Axum receives IQ (in-phase and quadrature) data from `rtl_tcp`, performs
decoding and DSP (digital signal processing), and serves the static Vite bundle.
The browser handles the interface and Canvas drawing.

## Requirements

- Rust (the project builds with Rust 1.103)
- Node.js and pnpm
- `rtl_tcp` from librtlsdr
- An RTL-SDR receiver for live data

## Build and run

Build the frontend first:

```sh
cd frontend
pnpm install
pnpm run build
cd ..
```

Then build and start the backend:

```sh
cargo run --release
```

Open <http://127.0.0.1:8000>. Vite has already emitted `frontend/dist`; Axum
serves those files directly, so no Node process is needed at runtime.

The backend launches `rtl_tcp` on startup and stops it on shutdown. Flight mode
requests 2.0 MSPS (megasamples per second) at 1,090 MHz with manual gain set to
49.6 dB. Radio and Spectrum use 1.2 MSPS with automatic gain by default; tuner
gain can be switched to a manual step in the reception settings.

To try the UI or API without an SDR receiver:

```sh
RADAR_DISABLE_SDR=1 cargo run
```

## Development

Run the backend on port 8000:

```sh
cargo run
```

In another terminal, start Vite:

```sh
cd frontend
pnpm run dev
```

Open <http://127.0.0.1:5173>. Vite proxies `/api` requests to the Axum backend,
including the audio and spectrum WebSockets.

## Receiver modes

There is one tuner and therefore one receive mode at a time. Flight uses the
RTL-SDR at 1,090 MHz; Radio and Spectrum retune the same dongle to the selected
frequency. Switching to Radio or Spectrum pauses ADS-B reception. Returning to
Flight restarts the 1,090 MHz worker. An aircraft is active for 8 seconds after
its last message, is dimmed with a dotted trail until 60 seconds, and is then
removed from the visible table and radar. Receiving it again resets its age.

The ICAO (International Civil Aviation Organization) address is cached in a
separate identity table for 5 minutes after expiry. If the aircraft returns
within that time, its previously learned callsign and squawk are restored.

Flight updates use a Server-Sent Events (SSE) stream at `/api/planes/stream`.
The server pushes the same snapshot shape as `/api/planes` once per second;
the browser uses the built-in `EventSource` reconnection behaviour. The
snapshot endpoint remains available for one-off requests.

Only contacts with at least two received messages are shown. Single-message
DF17/DF18 (Downlink Format 17/18) frames are kept in memory for the window, so
a second message promotes them to the table, but one-off pings and noise do not
create ghost rows.

Messages are grouped by the aircraft's 24-bit ICAO (International Civil
Aviation Organization) address, shown as six hexadecimal digits. The callsign is
not the primary key because it can be absent or change. Within DF17 Extended
Squitter and ICAO-addressed DF18 variants, the decoder extracts:

- aircraft identification, type codes 1–4 (callsign)
- surface position, type codes 5–8 (groundspeed and track only)
- airborne position, type codes 9–18 and 20–22 (altitude and position)
- airborne velocity, type code 19, groundspeed subtype (groundspeed and track)

Other DF17 message types — aircraft status, target state, operational status
and reserved types — are accepted but currently produce only the ICAO identity.
DF18 coarse TIS-B positions and addresses flagged as non-ICAO are skipped.

The same 1,090 MHz stream is also decoded as standard Mode S: DF4 provides
altitude, DF5 provides the transponder squawk, DF11 provides the ICAO address,
and DF20/DF21 provide altitude, squawk and Comm-B identification when available.
These replies have no position, so they add altitude/squawk to an existing
aircraft or appear in the **Other contacts** table below Traffic. The radar only
plots aircraft with a position.

DF4/DF5/DF20/DF21 address/parity replies do not have an ordinary CRC check, so
their derived ICAO is only allowed to update an address already confirmed by
ADS-B/DF11 or still present in the identity cache. This prevents noise from
creating hundreds of phantom Mode S contacts.

The Flight header shows the active 1,090 MHz profile. Its info icon reveals the
receiver details on hover or keyboard focus: 1,090 MHz, PPM (pulse-position
modulation), 2.0 MSPS, 49.6 dB manual gain, ADS-B DF17/DF18 and Mode S
DF4/DF5/DF11/DF20/DF21. The traffic table has an Imperial/Metric units toggle;
metric shows altitude in metres and groundspeed in km/h (distance remains in
km).

## Tracking types and protocol registry

The backend has a separate `tracking` module. A `TrackingType` owns the tuner
frequency, sample rate, gain and a `FormatProtocol` object; the SDR worker
receives that object instead of hard-coding ADS-B. The protocol's `decode`
method is called through `decode_signal(protocol, signal)` before results are
recorded and returned by the API.

The registry currently contains:

| Tracking type | Formats | Status |
| --- | --- | --- |
| ADS-B (1090ES) | DF17, DF18 | Available |
| Mode S (Standard) | DF4, DF5, DF11, DF20, DF21 | Available; no position |
| MLAT (Multilateration) | Borrowed DF4/DF5/DF11 replies | Needs multiple time-synchronised receivers |
| Mode A/C (Legacy) | Mode A squawk and Mode C altitude pulses | Pulse decoder not implemented |
| UAT (978 MHz) | Universal Access Transceiver | Needs a 978 MHz UAT-capable receiver and decoder |

The 1,090 MHz profile decodes ADS-B and Mode S Standard together from one
tuner. Mode A/C, MLAT and UAT remain unavailable. The registry is exposed at
`GET /api/tracking/types` so a profile selector can be added without putting
protocol details in the hardware worker.

Supported demodulation modes are WFM, NFM, AM, USB, LSB, CW and analogue PM.
Audio is mono 48 kHz PCM streamed over a WebSocket. Demodulation is analogue
only: digital voice, RDS, FM stereo decoding and digital data modes are not
included.

Changing the modulation applies immediately to the running demodulator. It does
not change the frequency; the **Tune** button commits only the edited frequency.

The reception settings also apply immediately without retuning:

- **Tuner gain** — automatic or a supported manual RTL-SDR gain step.
- **Squelch** — mutes audio when the estimated channel SNR (signal-to-noise
  ratio) stays below the
  selected threshold. It uses the centre of the FFT spectrum, with a short hold
  tail to avoid chatter.
- **Audio bandwidth** — a narrower or mode-default low-pass filter. Available
  choices follow the active modulation.
- **FM de-emphasis** — off, 50 µs (Australia/Europe) or 75 µs (Americas) for
  WFM broadcast. It is hidden outside WFM.
- **AI voice noise suppression** — an optional [RNNoise](https://github.com/xiph/rnnoise)
  stage (via the `nnnoiseless` crate, BSD-3-Clause) for AM, NFM, SSB, CW and PM.
  It is off by default, disabled for WFM/music, and automatically switched off
  when moving back to WFM. It processes 480-sample frames and is intended for
  speech, so it is experimental and may affect non-speech audio.

The Spectrum module shows a live 1.2 MHz RF slice (1024 display bins) with a
waterfall. Tune the centre frequency to inspect another part of the spectrum;
an RTL-SDR cannot show its full frequency range at once.

The accepted tuning range is 0.5–1766 MHz, but real reception depends on the
dongle and antenna. Standard R820T tuners cover roughly 24–1766 MHz. HF and
medium-wave reception needs an upconverter or direct-sampling support, such as
on an RTL-SDR Blog V4.

## Frequency directory

The Radio screen contains the **Tuner** and **Audio** cards at the top, followed
by the **Frequency directory**. Its **Refresh data** button calls the backend,
which downloads and stores these public, credential-free sources in SQLite:

- **EiBi shortwave schedules** — seasonal medium-wave/HF broadcast schedule
  with UTC time, active days, station, language, target region and transmitter
  site.
- **OurAirports airport frequencies** — airport names, type, country, region,
  city and frequency.
- **OnAir community FM and DAB scans** — crowd-reported FM and DAB/DAB+ channels
  with city, station or network, report count and last-seen date.
- **ACMA broadcast transmitters (Australia)** — official licensed AM, FM and
  DAB transmitters, with callsign, area, state and site details.
- **FCC licensed AM/FM (United States)** — licensed US AM and FM stations with
  callsign, city, state, power and licensee.
- **Ferrite fixed channel sets** — regulator-based channel plans for marine
  VHF, amateur radio, CB/UHF CB, FRS/GMRS, PMR, weather, aviation, emergency
  and business channels.
- **HearHam amateur repeaters** — operational analogue FM repeaters with
  frequency, offset, tone and location. Countries are derived from Natural
  Earth public-domain boundaries.
- **Ferrite amateur satellites** — FM and APRS transponder frequencies,
  uplinks, tones and status.

Data is stored at `data/catalogue.sqlite3`. Refreshing one source replaces only
that source's rows; if a download fails, its previous rows remain and the error
is shown in the Frequency directory. The database is created on first start and
is ignored by Git.

The browser groups results by **service → region → country** and can filter by
service, region, country or text search. For shortwave, the region is the
broadcast target area and the country is the broadcaster's origin country.
On desktop widths the Tuner and Audio cards stay pinned while the directory
scrolls underneath, so playback controls remain available. On narrower screens
they remain in normal flow because the stacked cards would cover too much of the
viewport.
Entries with a supported frequency and modulation can be tuned directly and
stay in the Radio screen. Rows are per transmitter: the same frequency and mode
can be reused at distant sites, so selecting another row with those same values
does not change what the receiver is tuned to. The selected row is marked
**Tuned**. DAB and APRS are listed for reference but are disabled for tuning
because the backend demodulates analogue audio only. Hong Kong SAR, Macao SAR
and Taiwan Province entries are grouped under China (PRC), with the subdivision
shown on each entry.

Coverage depends on the sources: FM/AM have official listings for Australia and
the United States but only crowd-sourced FM for many other countries. It is not
a complete global register of every transmitter, and digital television is not
included. The catalogue is a refreshed snapshot rather than confirmation that a
station is on air.

## API

- `GET /api/health` returns `{"status":"ok"}`.
- `GET /api/planes` returns visible aircraft with at least two messages. The
  response contains `count`, `active_secs`, `expiry_secs`,
  `identity_cache_secs`, and a `planes` array. Each plane includes `icao`,
  `callsign`, `altitude`, `latitude`, `longitude`, `groundspeed`, `track`,
  `squawk`, `msgs`, `first_seen`, `last_seen`, `trail`, `age_sec`, and
  `stale`.
- `GET /api/planes/stream` is a Server-Sent Events (SSE) stream of that same
  snapshot object, sent immediately on connect and then once per second. It
  uses the default `message` event and advertises a one-second retry delay;
  `KeepAlive` comments keep idle connections from timing out.
- `GET /api/tracking/types` returns the current tracking type and the
  tracking/protocol registry with availability and unavailable reasons.
- `GET /api/receiver/status` returns the active receiver mode, radio settings
  and active tracking type metadata.
- `POST /api/radio/tune` accepts `frequency_hz` and `modulation`, switches to
  Radio mode and tunes the receiver.
- `POST /api/radio/modulation` accepts `modulation` and changes only the software
  demodulation mode while Radio mode is active.
- `POST /api/radio/settings` accepts `gain_tenths_db`, `squelch_db`,
  `bandwidth_hz`, `deemphasis_us` and `noise_suppression` and applies reception
  settings without retuning the frequency.
- `POST /api/radar/activate` stops the radio worker and returns to Flight mode.
- `GET /api/radio/audio` is a WebSocket of little-endian signed 16-bit mono PCM
  at 48 kHz.
- `GET /api/radio/spectrum` is a WebSocket of JSON spectrum frames.
- `GET /api/catalogue` returns catalogue entries, facets and source status.
  Optional query parameters are `service`, `region`, `country`, `q` and `limit`.
- `POST /api/catalogue/refresh` downloads and replaces the public catalogue data.

The in-memory aircraft list resets when the backend restarts.

## Configuration

| Environment variable | Default | Purpose |
| --- | --- | --- |
| `RADAR_ADDR` | `127.0.0.1:8000` | Backend listening address |
| `RADAR_WEB_DIR` | `frontend/dist` | Directory containing the built Vite files |
| `RADAR_DISABLE_SDR` | unset | Any value disables SDR workers for UI/API development |
| `RADAR_API_TARGET` | `http://127.0.0.1:8000` | Vite development proxy target |
| `RADAR_CATALOGUE_DB` | `data/catalogue.sqlite3` | SQLite catalogue path |

## Checks

```sh
cargo fmt --all -- --check
cargo test
cargo clippy --all-targets -- -D warnings

cd frontend
pnpm run lint
pnpm run build
```

## Layout

```text
src/main.rs           Environment loading, wiring, listener and graceful shutdown
src/api/              HTTP/SSE/WebSocket handlers only (flight, radio, catalogue, tuner, tracking)
src/tuner/            The single-tuner coordinator: mode switching, workers, shutdown signal
src/hardware/         Shared rtl_tcp process ownership, connection and tuning commands
src/flight/           ADS-B/Mode S decoding, ICAO tracking, expiry and the flight worker
  model.rs            Aircraft state, snapshot DTOs and expiry constants
  tracker.rs          ICAO grouping, identity cache, pruning and stale marking
  tracking.rs         Tracking type registry and FormatProtocol contract
  decoder.rs          DF17/DF18 and standard Mode S frame decoders
  worker.rs           Flight worker loop
src/radio/            Analog radio feature
  model.rs            Modulation, config, settings and validation
  state.rs            Shared radio state and audio/spectrum broadcast channels
  dsp.rs              Demodulator, decimator, spectrum, SNR, de-emphasis and RNNoise
  worker.rs           Radio worker loop and tuning updates
src/catalogue/        Frequency catalogue feature
  model.rs            Catalogue query and response DTOs
  store.rs            SQLite schema, migrations and queries
  service.rs          List/refresh orchestration and shared state
  sources.rs          External source fetchers and parsers
  geography.rs        Country/subdivision normalisation and boundary lookup
frontend/src/         React modules and shared browser UI
frontend/src/modules/ Flight, Radio and Spectrum modules (Frequency directory is inside Radio)
frontend/src/components/ui/  shadcn/ui components
frontend/dist/        Generated Vite bundle served by Axum
Cargo.toml            Rust dependencies
frontend/package.json Frontend dependencies and scripts
```

Main workflows:

- **Flight:** `api/flight` → `flight::FlightTracker::snapshot` / SSE. The worker
  calls `flight::worker` → `flight::tracking::decode_signal` → `flight::decoder`
  → `FlightTracker::record`.
- **Tune:** API handler → `tuner::TunerController` → `radio::worker` →
  `hardware::rtl_tcp`.
- **Catalogue:** API handler → `catalogue::CatalogueState` → `catalogue::store`
  → SQLite; refresh also calls `catalogue::sources`.
