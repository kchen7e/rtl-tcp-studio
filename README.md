# RTL-TCP Studio

A local software-defined radio with a Rust/Axum backend and a Vite/React frontend
using Tailwind CSS and shadcn/ui. It has four browser modules:

- **Flight** — 1,090 MHz ADS-B (Automatic Dependent Surveillance–Broadcast)
  decoding, radar and aircraft table
- **Maritime** — VHF AIS (Automatic Identification System) decoding and an
  AIS contact table for vessels and aids to navigation
- **Radio** — tuner, live browser audio and the searchable frequency directory
- **Spectrum** — live FFT spectrum and waterfall with click-to-tune

Axum receives IQ (in-phase and quadrature) data from `rtl_tcp`, performs
decoding and DSP (digital signal processing), and serves the static Vite bundle.
The browser holds one app-level `/api/control` WebSocket for session ownership,
receiver notices and JSON snapshots/spectrum frames. Radio audio uses a separate
binary WebSocket only while playing. The browser handles the interface and
Canvas drawing.

## Requirements

- Rust (the project builds with Rust 1.103)
- Node.js and pnpm
- `rtl_tcp` from librtlsdr
- An RTL-SDR receiver for live data
- Network access to the geodata service for reference labels in a new area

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

The backend owns one `rtl_tcp` process and one persistent TCP connection to it.
It starts both when SDR hardware is first needed, waits for the real TCP
handshake, keeps the connection alive across Flight, Maritime and Radio profile
switches, and stops them on shutdown. A reader thread continuously receives IQ
samples, while the tuner sends tuning commands over the same full-duplex TCP
connection and routes samples to the active worker. Switching profiles changes
the tuning and active worker; it does not open or close the TCP connection, or
kill and respawn `rtl_tcp`. If the configured port or dongle is already in use,
the worker reports a startup failure rather than killing an unrelated process.

`rtl_tcp` is resolved from `RADAR_RTL_TCP_BIN` when set; otherwise it is looked
up in `PATH` and then in common macOS Homebrew/MacPorts and Linux install
locations. Startup captures recent `rtl_tcp` standard-error output, so
diagnostics such as `No supported devices found.` are included in the receiver
error shown in the UI. Activating the current mode retries a failed worker or
session, and the **Retry receiver** action (or `POST /api/receiver/retry`)
restarts the hardware for the active mode.

Flight mode requests 2.0 MSPS (megasamples per second) at 1,090 MHz with manual
gain set to 49.6 dB. Maritime mode requests 2.4 MSPS centred at 162.000 MHz with
automatic gain to receive both AIS channels. Radio and Spectrum use 1.2 MSPS
with automatic gain by default; tuner gain can be switched to a manual step in
the reception settings.

To try the UI or API without an SDR receiver:

```sh
RADAR_DISABLE_SDR=1 cargo run
```

## Tauri desktop app

The repository includes a Tauri v2 desktop shell under `src-tauri/`. It embeds
the Axum backend in the same process and loads the same UI from
`http://127.0.0.1:8000`, so the desktop window and an ordinary browser share the
single-client control lock.

Prerequisites:

- Rust and the Tauri v2 CLI: `cargo install tauri-cli --version "^2"`
- Node.js and pnpm
- macOS: Xcode Command Line Tools (system WebKit)
- Windows: WebView2 runtime and MSVC build tools
- Linux: WebKitGTK and the usual Tauri system packages
- A working system `rtl_tcp` for live reception; it is not bundled

Build the app and bundled installer:

```sh
cargo tauri build
```

The Tauri hook builds the frontend first. On macOS this produces:

```text
target/release/bundle/macos/RTL-TCP Studio.app
target/release/bundle/dmg/RTL-TCP Studio_1.0.0_<arch>.dmg
```

For a development launch, build the frontend once and run:

```sh
pnpm --dir frontend run build
cargo tauri dev
```

Runtime behaviour:

- The desktop window loads the embedded Axum server at `127.0.0.1:8000`. The
  built frontend files are bundled as Tauri resources and served from there.
- The catalogue database is stored in the platform app-data directory, for
  example `~/Library/Application Support/com.rtltcp.studio/catalogue.sqlite3` on
  macOS. `RADAR_CATALOGUE_DB` overrides it. On first launch after an upgrade
  from the former bundle identifier, an existing catalogue is copied to the new
  directory with SQLite's backup API if the new destination does not exist.
- Closing the window destroys the WebView and releases `/api/control`, but the
  Tauri process and Axum server remain alive. Use the tray/Dock **Open RTL-TCP
  Studio** action to recreate the window; a browser can claim the receiver while
  the window is closed.
- Tray **Quit RTL-TCP Studio** or the normal application quit shuts down the
  backend and `rtl_tcp`.
- `RADAR_ADDR`, `RADAR_DISABLE_SDR` and `RADAR_RTL_TCP_BIN` work as they do for
  the command-line backend.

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
including the control and audio WebSockets.

## Logging

The backend writes structured logs to standard error. Each entry includes a UTC
timestamp, level, module target and fields; normal API output is not sent to
standard output. Debug builds default to `info,rtl_adsb=debug`, while release
builds default to `info`, so receiver state changes remain visible without
unnecessary internal logs in production. Set `RUST_LOG` to override either,
for example `RUST_LOG=rtl_adsb=warn cargo run` or
`RUST_LOG=rtl_adsb=debug cargo run --release`.

The logging levels follow the API boundary and failure-handling path:

- **INFO** records each receiver-changing API request and its result: Radio and
  Spectrum tune, Radio modulation change, Radio and Spectrum settings changes,
  Flight/Maritime activation, radar reference requests, and catalogue refresh.
  It also records the initial receiver profile and shutdown.
- **DEBUG** records internal tuner, `rtl_tcp`, hardware and worker steps,
  read-only API requests, control-session and stream lifecycles, and normal
  worker activity. Periodic snapshot ticks are not logged.
- **WARN** records rejected API requests, recoverable `rtl_tcp` diagnostics and
  sample-stream failures.
- **ERROR** records failed API calls, unexpected background worker failures and
  receiver issues published to the frontend.

## Receiver modes

There is one tuner and therefore one receive mode at a time. Flight uses the
RTL-SDR at 1,090 MHz; Maritime uses it at 162.000 MHz for AIS; Radio and
Spectrum share the same dongle while keeping separate configurations. Radio
owns modulation, audio reception settings and its audio worker. Spectrum owns
its centre frequency, tuner gain and a dedicated FFT-only worker with no
demodulator or audio path. Switching profiles stops the previous worker,
retunes the receiver to the selected module's saved configuration and starts
only that worker, so the other receivers pause until selected again. If
`RADAR_DISABLE_SDR` is set, mode switches update the API state but no worker
starts.

In Flight mode an aircraft is active for 8 seconds after its last message, is
dimmed with a dotted trail until 60 seconds, and is then removed from the
visible table and radar. Receiving it again resets its age.

The ICAO (International Civil Aviation Organization) address is cached in a
separate identity table for 5 minutes after expiry. If the aircraft returns
within that time, its previously learned callsign and squawk are restored.

Flight updates are pushed over `/api/control` while the Flight view is
subscribed, once per second with the same snapshot shape as `/api/planes`. The
REST endpoint remains available for one-off requests.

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

## Maritime AIS

Maritime mode tunes the RTL-SDR to a 162.000 MHz centre frequency with a
2.4 MSPS sample rate and automatic gain. AIS uses two 25 kHz VHF channels:
channel A at 161.975 MHz and channel B at 162.025 MHz. The receiver runs a
digital down-converter (DDC) for each channel, then a 9,600 bit/s GMSK
(Gaussian minimum shift keying) demodulator, NRZI (non-return-to-zero inverted)
decoding, HDLC (High-Level Data Link Control) deframing and CRC-16 (cyclic
redundancy check) validation. Accepted frames are armoured as NMEA AIVDM
sentences and parsed into AIS message fields.

The decoder currently presents vessel and aid-to-navigation reports:

- Class A position reports (message types 1–3)
- Class A static and voyage-related data (type 5)
- Class B standard and extended position reports (types 18 and 19)
- Class B static data reports, both parts (type 24)
- Aid-to-navigation reports (type 21)

Other AIS message types are ignored for now. A contact is created from a single
CRC-valid message, unlike Flight's two-message threshold, because the AIS
physical layer and frame check already reject corrupt frames.

Contacts are grouped by MMSI (Maritime Mobile Service Identity), shown as nine
digits. The model retains the vessel name, call sign, IMO (International
Maritime Organization) number, destination, ship type, navigation status,
position, SOG (speed over ground in knots), COG (course over ground), true
heading, length and beam, message count, and first/last seen times. AIS reports
very slowly compared with ADS-B: a vessel can report only every few minutes at
anchor, so contacts become stale after 5 minutes and are removed after
30 minutes. AIS is a VHF line-of-sight service; range depends on antenna height,
terrain and the transmitting station, and is generally better near the coast
and on the water.

Maritime updates use the `/api/maritime/vessels` REST snapshot and the
`/api/control` WebSocket while the Maritime view is subscribed. The Maritime
header shows the active AIS profile; its info icon includes the centre
frequency, sample rate, channel frequencies, modulation and gain.

The Maritime tab includes a radar-style plot centred on the observer location with
25/50/100/200 km range selection. Positioned vessels are drawn as
heading-oriented boat markers with speed/course vectors; aids to navigation use
diamond markers, stale contacts are dimmed, and the selected contact is
highlighted. The plot shares the `RadarCanvas` mechanics with Flight: each
profile supplies a `RadarPlot` object containing its data, target identity,
position lookup and domain-specific drawing callback.

## Control WebSocket and receiver notices

The frontend opens one app-level WebSocket at `/api/control` per tab. It owns
the single-client session, carries receiver status and notices, and pushes
Flight/Maritime snapshots and Spectrum frames. It is the only JSON push
connection; Radio audio remains a separate binary WebSocket opened only while
playing.

On connection the server either sends:

```json
{
  "type": "claimed",
  "token": "7f2a...",
  "receiver": {
    "status": { "mode": "radio", "radio": { "frequency_hz": 100000000, "modulation": "am" } },
    "issue": null,
    "revision": 3
  }
}
```

or, when another tab or device owns the receiver:

```json
{ "type": "busy" }
```

The owning tab keeps the session token in memory and sends
`{"type":"subscribe","view":"flight"}` or `"maritime"`, `"radio"`, or
`"spectrum"`. The server then sends:

- `{"type":"planes","snapshot":{...}}` once per second for Flight.
- `{"type":"vessels","snapshot":{...}}` once per second for Maritime.
- `{"type":"spectrum","frame":{...}}` for Spectrum.
- `{"type":"receiver","receiver":{...}}` whenever receiver status or an issue
  changes.

`issue` is `null` when there is no active problem. A successful tuner change
publishes the new status, clears the issue and increments `revision`; a
background failure sets the issue and also increments it. The initial
`claimed` message carries the current snapshot, so a newly connected or
reconnected browser does not need event replay.

The browser blocks a second tab or device with **Receiver already in use**.
It does not displace the active owner. Closing the owning tab closes the
session WebSocket and releases ownership immediately. The server sends a
WebSocket Ping every 10 seconds and releases a session after 30 seconds without
a Pong, covering crashes and lost network connections. A second tab retries
every two seconds and claims only after the old session has ended. Refreshing
the owner follows the same close-then-reclaim flow.

Every other `/api` route requires the active token. `fetch` requests send it in
the `X-Client-Token` header; WebSocket connections send it in the `client`
query parameter. `/api/health` and `/api/control` are the only unauthenticated
routes. This is a single-client concurrency guard, not user authentication;
keep the backend on loopback or protect it with HTTPS on a trusted network.

The frontend renders warning and error issues as a notice in the active module.
Receiver-changing HTTP requests (tune, modulation, settings and profile
activation) time out after 15 seconds, so a failed request clears the
`Switching…` state and shows an error instead of waiting indefinitely.

## Location

The radar centre, the **You** marker and aircraft distances use the browser's
observer position rather than a fixed location. Radar reference labels are
loaded from the backend's local geodata cache for that position. The header
location control shows the current position source and opens the location
settings popover.

- **Use my location** requests one current position from the browser with
  `getCurrentPosition()` and applies it once. It does not watch or track the
  device; select it again to refresh the coordinates. Changing the display
  position does not retune the SDR.
- **Manual coordinates** override the device position. Latitude must be between
  -90 and 90 degrees and longitude between -180 and 180 degrees.
- The last device or manual position is saved in browser `localStorage`. After a
  reload it is labelled **Last known**.
- **Reset** restores the Coomera fallback.
- The observer coordinates are sent to the local backend to query the radar
  reference cache. When the cache must be refreshed, they are sent to the
  configured geodata service, which is Overpass by default.

Browser geolocation needs permission and a secure context. `http://127.0.0.1`
and `localhost` qualify; accessing the UI from another device over plain LAN
HTTP normally does not, so that setup needs HTTPS. Fix accuracy depends on the
device and browser: phone GNSS outdoors is typically metre-scale, while laptop
Wi-Fi positioning can be off by hundreds of metres. Use the receiver and antenna
location when it differs from the device viewing the UI.

## Radar reference geodata

Radar labels are dynamic and observer-relative. Flight references and Maritime
references live in separate SQLite tables in the same database as the frequency
catalogue:

- `geo_flight_places`: airports, cities, towns, villages, suburbs, quarters and
  neighbourhoods.
- `geo_maritime_places`: harbours, ports, marinas, cities and towns.
- `geo_fetch_state`: one cache-state row per module (`flight`, `maritime`)
  recording the last successful fetch centre, fetch radius, timestamp and
  source version. It is not an operation log.

Reference data is fetched from the OpenStreetMap Overpass API by default
(`RADAR_GEODATA_URL` overrides the endpoint). A module is refreshed when:

- it has no successful fetch state;
- the observer has moved more than **500 m** from the last fetch centre;
- any cached row lies outside the stored **200.5 km** fetch radius; or
- the stored source version no longer matches the current importer.

The 200.5 km radius is the maximum **200 km** radar range plus the 500 m
movement tolerance. A successful refresh replaces that module's rows in a
transaction and updates its fetch-state row. If the request fails, the previous
cache is retained and the radar shows **Reference labels unavailable**. An
empty area such as open ocean is a valid cached result and does not trigger
repeated downloads.

The selected radar range (25, 50, 100 or 200 km) filters the cached points with
haversine distance. Results are ordered by importance and distance, duplicate
names are suppressed, and at most 12 labels are returned per module.

OpenStreetMap reference data is © OpenStreetMap contributors and is available
under the Open Database Licence. The app displays this attribution over each
radar scope.

## Tracking types and protocol registry

The Flight profile uses a separate `tracking` module. A `TrackingType` owns the tuner
frequency, sample rate, gain and a `FormatProtocol` object; the SDR worker
receives that object instead of hard-coding ADS-B. The protocol's `decode`
method is called through `decode_signal(protocol, signal)` before results are
recorded and returned by the API. Maritime AIS has its own decoder and vessel
tracker rather than a Flight tracking type.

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
waterfall. Its dedicated worker computes FFT frames from raw IQ without
demodulation or audio. Spectrum keeps its own frequency and tuner gain,
independent of the Radio module, and starts at 433.920 MHz while Radio starts
at 90.9 MHz WFM. Tune the centre frequency to inspect another part of the
spectrum; an RTL-SDR cannot show its full frequency range at once.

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
- `GET /api/control` is the app-level WebSocket for client ownership, receiver
  updates and subscribed JSON data. See **Control WebSocket and receiver
  notices** for its message shapes.
- `GET /api/planes` returns visible aircraft with at least two messages. The
  response contains `count`, `active_secs`, `expiry_secs`,
  `identity_cache_secs`, and a `planes` array. Each plane includes `icao`,
  `callsign`, `altitude`, `latitude`, `longitude`, `groundspeed`, `track`,
  `squawk`, `msgs`, `first_seen`, `last_seen`, `trail`, `age_sec`, and
  `stale`.
- `GET /api/tracking/types` returns the current tracking type and the
  tracking/protocol registry with availability and unavailable reasons.
- `GET /api/receiver/status` returns the active receiver mode, Radio's config
  and settings, saved module states under `modules.radio` and
  `modules.spectrum`, and active tracking type metadata. The Spectrum state
  contains its frequency and tuner gain only.
- `GET /api/maritime/vessels` returns visible AIS contacts. The response
  contains `count`, `active_secs`, `expiry_secs` and a `vessels` array. Each
  contact includes `mmsi`, `kind` (`vessel` or `aid_to_navigation`), `name`,
  `callsign`, `imo_number`, `destination`, `ship_type`, `navigation_status`,
  `latitude`, `longitude`, `speed_over_ground_knots`,
  `course_over_ground_degrees`, `heading_degrees`, `length_metres`,
  `beam_metres`, `msgs`, `first_seen`, `last_seen`, `age_sec` and `stale`.
- `POST /api/radio/tune` accepts `frequency_hz` and `modulation`, switches to
  Radio mode and tunes the receiver using the Radio module's saved settings.
- `POST /api/spectrum/tune` accepts `frequency_hz`, switches
  to Spectrum mode and tunes the receiver using the Spectrum module's saved
  settings.
- `POST /api/spectrum/settings` accepts `gain_tenths_db` and changes the active
  Spectrum worker's tuner gain without retuning its frequency.
- `POST /api/radio/modulation` accepts `modulation` and changes only the software
  demodulation mode while Radio mode is active.
- `POST /api/radio/settings` accepts `gain_tenths_db`, `squelch_db`,
  `bandwidth_hz`, `deemphasis_us` and `noise_suppression` and applies reception
  settings while Radio mode is active without retuning the frequency.
- `POST /api/radar/activate` stops any Radio, Spectrum or Maritime worker and
  returns to Flight mode.
- `POST /api/maritime/activate` stops any Radio, Spectrum or Flight worker and
  switches to Maritime AIS mode.
- `POST /api/receiver/retry` restarts the active mode's worker and `rtl_tcp`
  session, publishing the result through the control WebSocket.
- `GET /api/radio/audio` is a WebSocket of little-endian signed 16-bit mono PCM
  at 48 kHz. It is opened only while playing and uses the `client` query token.
- `GET /api/catalogue` returns catalogue entries, facets and source status.
  Optional query parameters are `service`, `region`, `country`, `q` and `limit`.
- `POST /api/catalogue/refresh` downloads and replaces the public catalogue data.
- `POST /api/geodata/references` accepts `module` (`flight` or `maritime`),
  `latitude`, `longitude` and `range_km` (maximum 200). It ensures that module's
  cache is current, then returns `references`, `updated` and
  `fetch_radius_km`. Each reference contains `name`, `latitude`, `longitude`
  and `kind`.

All routes except `/api/health` and `/api/control` require the active
`X-Client-Token` header or `client` query token. Requests without the current
client token receive `423 Locked`.

The in-memory aircraft and AIS contact lists reset when the backend restarts.

## Configuration

| Environment variable | Default | Purpose |
| --- | --- | --- |
| `RADAR_ADDR` | `127.0.0.1:8000` | Backend listening address |
| `RADAR_WEB_DIR` | `frontend/dist` | Directory containing the built Vite files |
| `RADAR_DISABLE_SDR` | unset | Any value disables SDR workers for UI/API development |
| `RADAR_RTL_TCP_ADDR` | `127.0.0.1:1234` | Loopback address/port for the app-owned `rtl_tcp` bridge |
| `RADAR_RTL_TCP_BIN` | unset | Explicit `rtl_tcp` executable path; otherwise `PATH` and common install locations are searched |
| `RADAR_API_TARGET` | `http://127.0.0.1:8000` | Vite development proxy target |
| `RADAR_CATALOGUE_DB` | `data/catalogue.sqlite3` | SQLite catalogue path |
| `RADAR_GEODATA_URL` | `https://overpass-api.de/api/interpreter` | Overpass-compatible endpoint for radar reference data |
| `RUST_LOG` | `info` (release); `info,rtl_adsb=debug` (debug builds) | `tracing` filter for backend logs written to standard error |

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
src/lib.rs            Reusable embedded backend server API
src/client.rs         Single-client ownership gate and per-tab session token
src/dsp.rs            Shared IQ normalisation and FFT analysis
src/geo/              Observer-relative radar references
  mod.rs              Fetch radius, movement tolerance and module exports
  model.rs            Reference requests, responses and error types
  service.rs          SQLite cache rules, range filtering and ranking
  source.rs           Overpass query construction and response parsing
src/api/              HTTP/WebSocket/control handlers only (flight, maritime, radio, catalogue, geodata, tuner, tracking, control)
src/tuner/            The single-tuner coordinator: mode switching, workers, shutdown signal
src/hardware/         App-owned rtl_tcp process, persistent TCP session, sample fan-out and tuning commands
src-tauri/            Tauri v2 desktop shell, window/tray lifecycle and bundle configuration
src/flight/           ADS-B/Mode S decoding, ICAO tracking, expiry and the flight worker
  model.rs            Aircraft state, snapshot DTOs and expiry constants
  tracker.rs          ICAO grouping, identity cache, pruning and stale marking
  tracking.rs         Tracking type registry and FormatProtocol contract
  decoder.rs          DF17/DF18 and standard Mode S frame decoders
  worker.rs           Flight worker loop
src/maritime/         Maritime AIS profile
  model.rs            AIS channel plan, vessel state, snapshot DTOs and expiry
  decoder.rs          Dual-channel physical-layer decoder and AIS message mapping
  tracker.rs          MMSI grouping, pruning and stale marking
  worker.rs           Maritime worker loop
src/radio/            Analog radio feature
  mod.rs              Radio module preset and exports
  model.rs            Modulation, config, settings and validation
  state.rs            Shared radio state and audio broadcast channel
  dsp.rs              Demodulator, decimator, channel SNR, de-emphasis and RNNoise
  worker.rs           Radio worker loop and tuning updates
src/spectrum/         RF spectrum feature
  mod.rs              Spectrum module preset and exports
  model.rs            Frequency, tuner gain, validation and spectrum frame DTOs
  state.rs            Spectrum frame broadcast channel
  worker.rs           FFT-only spectrum worker and live tuning updates
src/catalogue/        Frequency catalogue feature
  model.rs            Catalogue query and response DTOs
  store.rs            SQLite schema, migrations and queries
  service.rs          List/refresh orchestration and shared state
  sources.rs          External source fetchers and parsers
  geography.rs        Country/subdivision normalisation and boundary lookup
frontend/src/         React modules and shared browser UI
frontend/src/modules/ Flight, Maritime, Radio and Spectrum modules (Frequency directory is inside Radio)
frontend/src/RadarCanvas.tsx  Shared canvas mechanics and the RadarPlot contract
frontend/src/radar-geometry.ts  Observer fallback, local projection and geographic references
frontend/src/flight-radar.ts  Aircraft plot mapping and drawing
frontend/src/maritime-radar.ts Vessel/aid plot mapping, markers and course vectors
frontend/src/radar-style.ts  Shared radar colours, selection ring and label drawing
frontend/src/useReceiverConnection.ts  App-level control WebSocket, session handshake and data subscriptions
frontend/src/ClientSessionGate.tsx  Connecting, busy and reconnect screen
frontend/src/VesselTable.tsx  AIS contact table and contact detail panel
frontend/src/components/ui/  shadcn/ui components
frontend/dist/        Generated Vite bundle served by Axum
Cargo.toml            Rust dependencies
frontend/package.json Frontend dependencies and scripts
```

Main workflows:

- **Flight:** `flight::worker` → `flight::tracking::decode_signal` →
  `flight::decoder` → `FlightTracker::record`; snapshots are served by
  `api/flight` and pushed over `api/control` while the Flight view is
  subscribed.
- **Maritime:** `maritime::worker` → `maritime::decoder::AisDecoder` →
  `VesselTracker::record`; snapshots are served by `api/maritime` and pushed
  over `api/control` while the Maritime view is subscribed.
- **Control WebSocket:** `api/control` acquires the per-tab `ClientGate`,
  subscribes to receiver events, accepts view subscriptions, and pushes
  `receiver`, `planes`, `vessels` and `spectrum` messages. The frontend
  `useReceiverConnection` hook owns the handshake, reconnect and UI gate.
- **Radar drawing:** `RadarCanvas` owns projection, range rings, references,
  culling and canvas mechanics; `flight-radar` and `maritime-radar` inject
  `RadarPlot` data and drawing callbacks.
- **Hardware bridge:** `tuner::TunerController` configures the shared
  `hardware::rtl_tcp::RtlTcpSession` and subscribes the active worker to its
  sample stream; the session keeps the process and TCP connection open for the
  whole backend lifetime.
- **Tune:** API handler → `tuner::TunerController` → `radio::worker` →
  `hardware::rtl_tcp`.
- **Catalogue:** API handler → `catalogue::CatalogueState` → `catalogue::store`
  → SQLite; refresh also calls `catalogue::sources`.

## Credits

AIS physical-layer decoding uses the `xng-mode-ais` crate from
[airframesio/xng](https://github.com/airframesio/xng) (MIT OR Apache-2.0).
AIS message parsing uses the `ais` crate (Apache-2.0).
