import { useState } from 'react'
import type { FormEvent } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  FREQUENCY_PRESETS,
  MAX_FREQUENCY_HZ,
  MIN_FREQUENCY_HZ,
  MODULATION_OPTIONS,
  formatFrequency,
  getModulationOption,
} from '../radio-options'
import type { Modulation, RadioConfig } from '../types'

interface TunerControlsProps {
  config: RadioConfig
  disabled?: boolean
  onTune: (config: RadioConfig) => Promise<void>
}

function frequencyInputValue(frequencyHz: number): string {
  return String(Number((frequencyHz / 1_000_000).toFixed(6)))
}

export function TunerControls({
  config,
  disabled = false,
  onTune,
}: TunerControlsProps) {
  const initialPreset = FREQUENCY_PRESETS.find(
    (preset) =>
      preset.frequency_hz === config.frequency_hz &&
      preset.modulation === config.modulation,
  )
  const [frequencyMhz, setFrequencyMhz] = useState(
    frequencyInputValue(config.frequency_hz),
  )
  const [modulation, setModulation] = useState<Modulation>(config.modulation)
  const [selectedPresetId, setSelectedPresetId] = useState(
    initialPreset?.id ?? 'custom',
  )
  const [pending, setPending] = useState(false)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)

  const tune = async (nextConfig: RadioConfig): Promise<boolean> => {
    setPending(true)
    setErrorMessage(null)
    try {
      await onTune(nextConfig)
      return true
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : 'The receiver could not tune.',
      )
      return false
    } finally {
      setPending(false)
    }
  }

  const submitFrequency = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const megahertz = Number(frequencyMhz)
    const frequencyHz = Math.round(megahertz * 1_000_000)

    if (
      !Number.isFinite(megahertz) ||
      frequencyHz < MIN_FREQUENCY_HZ ||
      frequencyHz > MAX_FREQUENCY_HZ
    ) {
      setErrorMessage(
        `Enter a frequency between ${(MIN_FREQUENCY_HZ / 1_000_000).toFixed(3)} and ${(MAX_FREQUENCY_HZ / 1_000_000).toFixed(1)} MHz.`,
      )
      return
    }

    void tune({ frequency_hz: frequencyHz, modulation })
  }

  const customMode = selectedPresetId === 'custom'
  const modulationOption = getModulationOption(modulation)
  const controlsDisabled = disabled || pending
  const editDisabled = controlsDisabled || !customMode

  return (
    <div className="min-w-0 space-y-3">
      <div className="grid min-w-0 grid-cols-1 gap-4 md:grid-cols-[minmax(0,1.35fr)_minmax(0,0.85fr)_minmax(0,0.8fr)]">
        <div className="min-w-0 space-y-1.5">
          <Label htmlFor="band-preset">Band preset</Label>
          <Select
            value={selectedPresetId}
            disabled={controlsDisabled}
            onValueChange={(value) => {
              if (value === 'custom') {
                setSelectedPresetId('custom')
                setModulation(config.modulation)
                return
              }
              const preset = FREQUENCY_PRESETS.find((item) => item.id === value)
              if (preset) {
                const previousPresetId = selectedPresetId
                const previousFrequencyMhz = frequencyMhz
                const previousModulation = modulation
                setSelectedPresetId(preset.id)
                setFrequencyMhz(frequencyInputValue(preset.frequency_hz))
                setModulation(preset.modulation)

                void tune({
                  frequency_hz: preset.frequency_hz,
                  modulation: preset.modulation,
                }).then((success) => {
                  if (success) return
                  setSelectedPresetId(previousPresetId)
                  setFrequencyMhz(previousFrequencyMhz)
                  setModulation(previousModulation)
                })
              }
            }}
          >
            <SelectTrigger id="band-preset" className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper">
              <SelectItem value="custom">Custom frequency and modulation</SelectItem>
              {FREQUENCY_PRESETS.map((preset) => (
                <SelectItem key={preset.id} value={preset.id}>
                  {preset.label} · {preset.detail}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        <form className="min-w-0 space-y-1.5" onSubmit={submitFrequency}>
          <Label htmlFor="frequency-mhz">Frequency (MHz)</Label>
          <div className="flex gap-2">
            <Input
              id="frequency-mhz"
              type="number"
              inputMode="decimal"
              step="0.001"
              min={MIN_FREQUENCY_HZ / 1_000_000}
              max={MAX_FREQUENCY_HZ / 1_000_000}
              value={frequencyMhz}
              disabled={editDisabled}
              className="min-w-0 flex-1 font-mono"
              onChange={(event) => setFrequencyMhz(event.target.value)}
            />
            <Button type="submit" disabled={editDisabled} className="shrink-0">
              Tune
            </Button>
          </div>
        </form>

        <div className="min-w-0 space-y-1.5">
          <Label htmlFor="modulation">Modulation</Label>
          <Select
            value={modulation}
            disabled={editDisabled}
            onValueChange={(value) => setModulation(value as Modulation)}
          >
            <SelectTrigger id="modulation" className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper">
              {MODULATION_OPTIONS.map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {option.label} — {option.description}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
        <p>
          {modulationOption.description}{' '}
          {customMode
            ? 'Edit both fields, then press Tune.'
            : 'Preset values are fixed; choose Custom to edit them.'}
        </p>
        <p className="font-mono">{formatFrequency(config.frequency_hz)}</p>
      </div>

      {errorMessage && (
        <p role="alert" className="text-xs text-destructive">
          {errorMessage}
        </p>
      )}
    </div>
  )
}
