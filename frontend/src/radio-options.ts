import type { Modulation, RadioConfig } from './types'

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

export interface FrequencyPreset extends RadioConfig {
  id: string
  label: string
  detail: string
}

export const FREQUENCY_PRESETS: FrequencyPreset[] = [
  {
    id: 'fm-90-9',
    label: 'FM broadcast · 90.9 MHz',
    detail: 'WFM',
    frequency_hz: 90_900_000,
    modulation: 'wfm',
  },
  {
    id: 'am-612',
    label: 'AM broadcast · 612 kHz',
    detail: 'AM',
    frequency_hz: 612_000,
    modulation: 'am',
  },
  {
    id: 'highway-uhf-40',
    label: 'Highway UHF CB · 477.400 MHz',
    detail: 'Ch 40 · NFM',
    frequency_hz: 477_400_000,
    modulation: 'nfm',
  },
  {
    id: 'highway-27mhz-8',
    label: '27 MHz highway CB · 27.055 MHz',
    detail: 'Ch 8 · AM',
    frequency_hz: 27_055_000,
    modulation: 'am',
  },
  {
    id: 'airband-124-7',
    label: 'Aviation airband · 124.7 MHz',
    detail: 'AM',
    frequency_hz: 124_700_000,
    modulation: 'am',
  },
  {
    id: 'marine-ch16',
    label: 'Marine VHF Ch 16 · 156.8 MHz',
    detail: 'NFM',
    frequency_hz: 156_800_000,
    modulation: 'nfm',
  },
  {
    id: 'uhf-cb-1',
    label: 'UHF CB Ch 1 · 476.425 MHz',
    detail: 'NFM',
    frequency_hz: 476_425_000,
    modulation: 'nfm',
  },
  {
    id: 'shortwave-9-62',
    label: 'Shortwave 31 m example · 9.62 MHz',
    detail: 'AM example',
    frequency_hz: 9_620_000,
    modulation: 'am',
  },
  {
    id: 'amateur-2m',
    label: '2 m voice calling · 146.500 MHz',
    detail: 'NFM',
    frequency_hz: 146_500_000,
    modulation: 'nfm',
  },
]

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
