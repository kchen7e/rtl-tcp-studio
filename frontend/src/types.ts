export type TrailPoint = [latitude: number, longitude: number, timestamp: number]

export interface Plane {
  icao: string
  callsign: string | null
  altitude: number | null
  latitude: number | null
  longitude: number | null
  groundspeed: number | null
  track: number | null
  msgs: number
  first_seen: number
  last_seen: number
  trail: TrailPoint[]
  age_sec: number
}

export interface PlanesResponse {
  count: number
  window_mins: number
  planes: Plane[]
}

export type Modulation = 'wfm' | 'nfm' | 'am' | 'usb' | 'lsb' | 'cw' | 'pm'

export interface RadioConfig {
  frequency_hz: number
  modulation: Modulation
}

export type ReceiverMode = 'radar' | 'radio'

export interface ReceiverStatus {
  mode: ReceiverMode
  radio: RadioConfig
  sdr_enabled: boolean
}

export interface SpectrumFrame {
  center_hz: number
  sample_rate_hz: number
  bin_width_hz: number
  bins: number[]
}
