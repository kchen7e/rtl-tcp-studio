import type { Modulation } from './types'

export const MIN_FREQUENCY_HZ = 500_000
export const MAX_FREQUENCY_HZ = 1_766_000_000

export interface ModulationOption {
  value: Modulation
  label: string
  description: string
}

export const MODULATION_OPTIONS: ModulationOption[] = [
  {
    value: 'wfm',
    label: 'WFM',
    description: 'Wideband FM for broadcast music stations.',
  },
  {
    value: 'nfm',
    label: 'NFM',
    description: 'Narrowband FM for marine, amateur and UHF channels.',
  },
  {
    value: 'am',
    label: 'AM',
    description: 'Amplitude modulation for medium wave and aviation voice.',
  },
  {
    value: 'usb',
    label: 'USB',
    description: 'Upper sideband for shortwave and HF voice.',
  },
  {
    value: 'lsb',
    label: 'LSB',
    description: 'Lower sideband for amateur and HF voice.',
  },
  {
    value: 'cw',
    label: 'CW',
    description: 'Morse code tone with a narrow filter.',
  },
  {
    value: 'pm',
    label: 'PM',
    description: 'Analogue phase modulation.',
  },
]

export const TUNER_GAIN_OPTIONS_TENTHS_DB = [
  0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297,
  328, 338, 364, 372, 386, 402, 421, 434, 439, 445, 480, 496,
]

export const SQUELCH_OPTIONS_DB = [6, 12, 18, 24, 30]

const BANDWIDTH_OPTIONS_HZ: Record<Modulation, number[]> = {
  wfm: [12_000, 10_000, 8_000],
  nfm: [5_000, 3_500, 2_500],
  am: [4_000, 3_000, 2_500],
  usb: [2_400, 1_800, 1_200],
  lsb: [2_400, 1_800, 1_200],
  cw: [500, 350, 250],
  pm: [5_000, 3_500, 2_500],
}

const DEFAULT_BANDWIDTH_HZ: Record<Modulation, number> = {
  wfm: 15_000,
  nfm: 7_000,
  am: 5_000,
  usb: 3_000,
  lsb: 3_000,
  cw: 650,
  pm: 7_000,
}

export function bandwidthOptionsHz(modulation: Modulation): number[] {
  return BANDWIDTH_OPTIONS_HZ[modulation]
}

export function defaultBandwidthHz(modulation: Modulation): number {
  return DEFAULT_BANDWIDTH_HZ[modulation]
}

export function formatBandwidth(bandwidthHz: number): string {
  if (bandwidthHz >= 1_000) {
    return `${Number((bandwidthHz / 1_000).toFixed(1))} kHz`
  }
  return `${bandwidthHz} Hz`
}

export function formatFrequency(frequencyHz: number): string {
  if (frequencyHz >= 1_000_000) {
    return `${(frequencyHz / 1_000_000).toFixed(3)} MHz`
  }
  return `${(frequencyHz / 1_000).toFixed(1)} kHz`
}

export function formatSpan(sampleRateHz: number): string {
  return `${(sampleRateHz / 1_000_000).toFixed(2)} MHz span`
}

export function getModulationOption(modulation: Modulation): ModulationOption {
  return (
    MODULATION_OPTIONS.find((option) => option.value === modulation) ??
    MODULATION_OPTIONS[0]
  )
}
