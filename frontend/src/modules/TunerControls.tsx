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
  MODULATION_OPTIONS,
  formatFrequency,
  getModulationOption,
} from '../radio-options'
import type { Modulation, RadioConfig } from '../types'

interface TunerControlsProps {
  config: RadioConfig
  disabled?: boolean
  onTune: (config: RadioConfig) => Promise<void>
  onModulationChange: (modulation: Modulation) => Promise<void>
}

function frequencyInputValue(frequencyHz: number): string {
  return String(Number((frequencyHz / 1_000_000).toFixed(6)))
}

export function TunerControls({
  config,
  disabled = false,
  onTune,
  onModulationChange,
}: TunerControlsProps) {
  const [frequencyMhz, setFrequencyMhz] = useState(
    frequencyInputValue(config.frequency_hz),
  )
  const [frequencyPending, setFrequencyPending] = useState(false)
  const [modulationPending, setModulationPending] = useState(false)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)

  const applyFrequency = async (frequencyHz: number) => {
    setFrequencyPending(true)
    setErrorMessage(null)
    try {
      await onTune({
        frequency_hz: frequencyHz,
        modulation: config.modulation,
      })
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

  const applyModulation = async (nextModulation: Modulation) => {
    if (nextModulation === config.modulation) return
    setModulationPending(true)
    setErrorMessage(null)
    try {
      await onModulationChange(nextModulation)
    } catch (error) {
      setErrorMessage(
        error instanceof Error
          ? error.message
          : 'The receiver could not change modulation.',
      )
    } finally {
      setModulationPending(false)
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

  const controlsDisabled =
    disabled || frequencyPending || modulationPending
  const minimumMhz = MIN_FREQUENCY_HZ / 1_000_000
  const maximumMhz = MAX_FREQUENCY_HZ / 1_000_000
  const frequencyNumber = Number(frequencyMhz)
  const frequencyOutOfRange =
    frequencyMhz.trim() !== '' &&
    (!Number.isFinite(frequencyNumber) ||
      frequencyNumber < minimumMhz ||
      frequencyNumber > maximumMhz)
  const modulationOption = getModulationOption(config.modulation)

  return (
    <div className="min-w-0 space-y-3">
      <div className="grid min-w-0 grid-cols-1 gap-4 md:grid-cols-[minmax(0,1fr)_minmax(0,0.8fr)]">
        <form
          className="min-w-0 space-y-1.5"
          onSubmit={submitFrequency}
          noValidate
        >
          <Label htmlFor="frequency-mhz">Frequency (MHz)</Label>
          <div className="flex gap-2">
            <Input
              id="frequency-mhz"
              type="number"
              inputMode="decimal"
              step="0.001"
              min={minimumMhz}
              max={maximumMhz}
              value={frequencyMhz}
              disabled={controlsDisabled}
              className="min-w-0 flex-1 font-mono"
              aria-describedby="frequency-range-tip"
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
            id="frequency-range-tip"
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
          <Label htmlFor="modulation">Modulation</Label>
          <Select
            value={config.modulation}
            disabled={controlsDisabled}
            onValueChange={(value) => {
              void applyModulation(value as Modulation)
            }}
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
          <p className="text-[10px] leading-snug text-muted-foreground">
            {modulationPending ? 'Applying modulation…' : 'Applies immediately.'}
          </p>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
        <p>{modulationOption.description}</p>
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
