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
