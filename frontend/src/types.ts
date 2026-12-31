export type TrailPoint = [latitude: number, longitude: number, timestamp: number]

export type ObserverLocationSource =
  | 'default'
  | 'current'
  | 'manual'
  | 'remembered'

export interface ObserverLocation {
  latitude: number
  longitude: number
  accuracyMetres: number | null
  source: ObserverLocationSource
}

export type IssueSeverity = 'warning' | 'error'

export interface ReceiverIssue {
  severity: IssueSeverity
  source: string
  message: string
  timestamp: number
}

export interface Plane {
  icao: string
  callsign: string | null
  altitude: number | null
  latitude: number | null
  longitude: number | null
  groundspeed: number | null
  track: number | null
  squawk: string | null
  msgs: number
  first_seen: number
  last_seen: number
  trail: TrailPoint[]
  age_sec: number
  stale: boolean
}

export interface PlanesResponse {
  count: number
  active_secs: number
  expiry_secs: number
  identity_cache_secs: number
  planes: Plane[]
}

export type ContactKind = 'vessel' | 'aid_to_navigation'

export interface Vessel {
  mmsi: number
  kind: ContactKind
  name: string | null
  callsign: string | null
  imo_number: number | null
  destination: string | null
  ship_type: string | null
  navigation_status: string | null
  latitude: number | null
  longitude: number | null
  speed_over_ground_knots: number | null
  course_over_ground_degrees: number | null
  heading_degrees: number | null
  length_metres: number | null
  beam_metres: number | null
  msgs: number
  first_seen: number
  last_seen: number
  age_sec: number
  stale: boolean
}

export interface VesselsResponse {
  count: number
  active_secs: number
  expiry_secs: number
  vessels: Vessel[]
}

export type Modulation = 'wfm' | 'nfm' | 'am' | 'usb' | 'lsb' | 'cw' | 'pm'

export interface RadioConfig {
  frequency_hz: number
  modulation: Modulation
}

export interface RadioSettings {
  gain_tenths_db: number | null
  squelch_db: number | null
  bandwidth_hz: number | null
  deemphasis_us: number | null
  noise_suppression: boolean
}

export interface RadioModuleState {
  config: RadioConfig
  settings: RadioSettings
}

export interface SpectrumConfig {
  frequency_hz: number
}

export interface SpectrumSettings {
  gain_tenths_db: number | null
}

export interface SpectrumModuleState {
  config: SpectrumConfig
  settings: SpectrumSettings
}

export interface ReceiverModulesStatus {
  radio: RadioModuleState
  spectrum: SpectrumModuleState
}

export type ReceiverMode = 'radar' | 'maritime' | 'radio' | 'spectrum'

export interface TrackingTypeInfo {
  id: string
  name: string
  formats: string
  how_it_works: string
  sends: string
  frequency_hz: number | null
  sample_rate_hz: number | null
  manual_gain_tenths_db: number | null
  available: boolean
  unavailable_reason: string | null
}

export interface ReceiverStatus {
  mode: ReceiverMode
  radio: RadioConfig
  settings: RadioSettings
  modules: ReceiverModulesStatus
  tracking: TrackingTypeInfo
  sdr_enabled: boolean
}

export interface ReceiverSnapshot {
  status: ReceiverStatus
  issue: ReceiverIssue | null
  revision: number
}

export type UnitSystem = 'imperial' | 'metric'

export interface SpectrumFrame {
  center_hz: number
  sample_rate_hz: number
  bin_width_hz: number
  bins: number[]
}

export type RadarReferenceModule = 'flight' | 'maritime'

export interface RadarReference {
  name: string
  latitude: number
  longitude: number
  kind: string
}

export interface RadarReferencesResponse {
  references: RadarReference[]
  updated: boolean
  fetch_radius_km: number
}

export type ControlView = 'flight' | 'maritime' | 'radio' | 'spectrum'

export type ControlMessage =
  | { type: 'busy' }
  | { type: 'claimed'; token: string; receiver: ReceiverSnapshot }
  | { type: 'receiver'; receiver: ReceiverSnapshot }
  | { type: 'planes'; snapshot: PlanesResponse }
  | { type: 'vessels'; snapshot: VesselsResponse }
  | { type: 'spectrum'; frame: SpectrumFrame }

export interface CatalogueEntry {
  id: number
  source: string
  service: string
  service_label: string
  region: string
  region_label: string
  country: string
  country_code: string
  subdivision: string | null
  title: string
  subtitle: string | null
  frequency_hz: number | null
  modulation: string | null
  time_utc: string | null
  days: string | null
  language: string | null
  location: string | null
  details: string | null
}

export interface CatalogueFacet {
  value: string
  label: string
  count: number
}

export interface CatalogueSourceSummary {
  id: string
  label: string
  url: string
  entry_count: number
  last_refresh: string | null
  last_error: string | null
}

export interface CatalogueResponse {
  last_refresh: string | null
  sources: CatalogueSourceSummary[]
  total: number
  limit: number
  entries: CatalogueEntry[]
  facets: {
    services: CatalogueFacet[]
    regions: CatalogueFacet[]
    countries: CatalogueFacet[]
  }
}

export interface CatalogueRefreshReport {
  refreshed_at: string
  total_entries: number
  sources: CatalogueSourceSummary[]
}
