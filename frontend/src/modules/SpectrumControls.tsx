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
  MAX_FREQUENCY_HZ,
  MIN_FREQUENCY_HZ,
  TUNER_GAIN_OPTIONS_TENTHS_DB,
  formatFrequency,
} from '../radio-options'
import type { SpectrumConfig, SpectrumSettings } from '../types'

interface SpectrumControlsProps {
  config: SpectrumConfig
  settings: SpectrumSettings
  disabled?: boolean
  onTune: (config: SpectrumConfig) => Promise<void>
  onSettingsChange: (settings: SpectrumSettings) => Promise<void>
}

function frequencyInputValue(frequencyHz: number): string {
  return String(Number((frequencyHz / 1_000_000).toFixed(6)))
}

export function SpectrumControls({
  config,
  settings,
  disabled = false,
  onTune,
  onSettingsChange,
}: SpectrumControlsProps) {
  const [frequencyMhz, setFrequencyMhz] = useState(
    frequencyInputValue(config.frequency_hz),
  )
  const [frequencyPending, setFrequencyPending] = useState(false)
  const [settingsPending, setSettingsPending] = useState(false)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)

  const applyFrequency = async (frequencyHz: number) => {
    setFrequencyPending(true)
    setErrorMessage(null)
    try {
      await onTune({ frequency_hz: frequencyHz })
    } catch (error) {
      setErrorMessage(
        error instanceof Error
          ? error.message
          : 'The receiver could not tune.',
      )
    } finally {
      setFrequencyPending(false)
    }
  }

  const applySettings = async (nextSettings: SpectrumSettings) => {
    if (nextSettings.gain_tenths_db === settings.gain_tenths_db) return
    setSettingsPending(true)
    setErrorMessage(null)
    try {
      await onSettingsChange(nextSettings)
    } catch (error) {
      setErrorMessage(
        error instanceof Error
          ? error.message
          : 'The receiver could not apply the tuner gain.',
      )
    } finally {
      setSettingsPending(false)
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

    void applyFrequency(frequencyHz)
  }

  const controlsDisabled = disabled || frequencyPending || settingsPending
  const minimumMhz = MIN_FREQUENCY_HZ / 1_000_000
  const maximumMhz = MAX_FREQUENCY_HZ / 1_000_000
  const frequencyNumber = Number(frequencyMhz)
  const frequencyOutOfRange =
    frequencyMhz.trim() !== '' &&
    (!Number.isFinite(frequencyNumber) ||
      frequencyNumber < minimumMhz ||
      frequencyNumber > maximumMhz)

  return (
    <div className="min-w-0 space-y-4">
      <div className="grid min-w-0 grid-cols-1 gap-4 md:grid-cols-[minmax(0,1fr)_minmax(0,0.7fr)]">
        <form
          className="min-w-0 space-y-1.5"
          onSubmit={submitFrequency}
          noValidate
        >
          <Label htmlFor="spectrum-frequency-mhz">Frequency (MHz)</Label>
          <div className="flex gap-2">
            <Input
              id="spectrum-frequency-mhz"
              type="number"
              inputMode="decimal"
              step="0.001"
              min={minimumMhz}
              max={maximumMhz}
              value={frequencyMhz}
              disabled={controlsDisabled}
              className="min-w-0 flex-1 font-mono"
              aria-describedby="spectrum-frequency-range-tip"
              aria-invalid={frequencyOutOfRange || undefined}
              onChange={(event) => {
                setFrequencyMhz(event.target.value)
                setErrorMessage(null)
              }}
            />
            <Button type="submit" disabled={controlsDisabled} className="shrink-0">
              Tune
            </Button>
          </div>
          <p
            id="spectrum-frequency-range-tip"
            className={
              frequencyOutOfRange
                ? 'text-[10px] leading-snug text-destructive'
                : 'text-[10px] leading-snug text-muted-foreground'
            }
          >
            Allowed range: {minimumMhz.toFixed(3)}–{maximumMhz.toFixed(1)} MHz
          </p>
        </form>

        <div className="min-w-0 space-y-1.5">
          <Label htmlFor="spectrum-tuner-gain">Tuner gain</Label>
          <Select
            value={
              settings.gain_tenths_db == null
                ? 'auto'
                : String(settings.gain_tenths_db)
            }
            disabled={controlsDisabled}
            onValueChange={(value) => {
              void applySettings({
                gain_tenths_db: value === 'auto' ? null : Number(value),
              })
            }}
          >
            <SelectTrigger id="spectrum-tuner-gain" className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper">
              <SelectItem value="auto">Automatic</SelectItem>
              {TUNER_GAIN_OPTIONS_TENTHS_DB.map((tenths) => (
                <SelectItem key={tenths} value={String(tenths)}>
                  {(tenths / 10).toFixed(1)} dB
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p className="text-[10px] leading-snug text-muted-foreground">
            {settingsPending ? 'Applying tuner gain…' : 'Gain affects the RF input and FFT levels.'}
          </p>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
        <p>
          {settingsPending
            ? 'Applying tuner gain…'
            : 'Changes apply immediately.'}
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
