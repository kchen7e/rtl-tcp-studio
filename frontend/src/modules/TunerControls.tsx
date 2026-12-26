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
  SQUELCH_OPTIONS_DB,
  TUNER_GAIN_OPTIONS_TENTHS_DB,
  bandwidthOptionsHz,
  defaultBandwidthHz,
  formatBandwidth,
  formatFrequency,
  getModulationOption,
} from '../radio-options'
import type { Modulation, RadioConfig, RadioSettings } from '../types'

interface TunerControlsProps {
  config: RadioConfig
  settings: RadioSettings
  disabled?: boolean
  onTune: (config: RadioConfig) => Promise<void>
  onModulationChange: (modulation: Modulation) => Promise<void>
  onSettingsChange: (settings: RadioSettings) => Promise<void>
}

function frequencyInputValue(frequencyHz: number): string {
  return String(Number((frequencyHz / 1_000_000).toFixed(6)))
}

export function TunerControls({
  config,
  settings,
  disabled = false,
  onTune,
  onModulationChange,
  onSettingsChange,
}: TunerControlsProps) {
  const [frequencyMhz, setFrequencyMhz] = useState(
    frequencyInputValue(config.frequency_hz),
  )
  const [frequencyPending, setFrequencyPending] = useState(false)
  const [modulationPending, setModulationPending] = useState(false)
  const [settingsPending, setSettingsPending] = useState(false)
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

  const applySettings = async (nextSettings: RadioSettings) => {
    if (
      nextSettings.gain_tenths_db === settings.gain_tenths_db &&
      nextSettings.squelch_db === settings.squelch_db &&
      nextSettings.bandwidth_hz === settings.bandwidth_hz &&
      nextSettings.deemphasis_us === settings.deemphasis_us &&
      nextSettings.noise_suppression === settings.noise_suppression
    ) {
      return
    }
    setSettingsPending(true)
    setErrorMessage(null)
    try {
      await onSettingsChange(nextSettings)
    } catch (error) {
      setErrorMessage(
        error instanceof Error
          ? error.message
          : 'The receiver could not apply the reception settings.',
      )
    } finally {
      setSettingsPending(false)
    }
  }

  const updateSettings = (patch: Partial<RadioSettings>) => {
    void applySettings({ ...settings, ...patch })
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
    disabled || frequencyPending || modulationPending || settingsPending
  const minimumMhz = MIN_FREQUENCY_HZ / 1_000_000
  const maximumMhz = MAX_FREQUENCY_HZ / 1_000_000
  const frequencyNumber = Number(frequencyMhz)
  const frequencyOutOfRange =
    frequencyMhz.trim() !== '' &&
    (!Number.isFinite(frequencyNumber) ||
      frequencyNumber < minimumMhz ||
      frequencyNumber > maximumMhz)
  const modulationOption = getModulationOption(config.modulation)
  const bandwidthOptions = bandwidthOptionsHz(config.modulation)
  const defaultBandwidth = defaultBandwidthHz(config.modulation)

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

      <div className="min-w-0 space-y-2">
        <p className="text-[11px] font-medium text-muted-foreground">
          Reception settings
        </p>
        <div className="grid min-w-0 gap-3 sm:grid-cols-2 xl:grid-cols-4">
          <div className="min-w-0 space-y-1.5">
            <Label htmlFor="tuner-gain">Tuner gain</Label>
            <Select
              value={
                settings.gain_tenths_db == null
                  ? 'auto'
                  : String(settings.gain_tenths_db)
              }
              disabled={controlsDisabled}
              onValueChange={(value) =>
                updateSettings({
                  gain_tenths_db: value === 'auto' ? null : Number(value),
                })
              }
            >
              <SelectTrigger id="tuner-gain" className="w-full">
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
          </div>

          <div className="min-w-0 space-y-1.5">
            <Label htmlFor="squelch">Squelch</Label>
            <Select
              value={
                settings.squelch_db == null
                  ? 'off'
                  : String(settings.squelch_db)
              }
              disabled={controlsDisabled}
              onValueChange={(value) =>
                updateSettings({
                  squelch_db: value === 'off' ? null : Number(value),
                })
              }
            >
              <SelectTrigger id="squelch" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent position="popper">
                <SelectItem value="off">Off</SelectItem>
                {SQUELCH_OPTIONS_DB.map((decibels) => (
                  <SelectItem key={decibels} value={String(decibels)}>
                    {decibels} dB SNR
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

          <div className="min-w-0 space-y-1.5">
            <Label htmlFor="bandwidth">Audio bandwidth</Label>
            <Select
              value={
                settings.bandwidth_hz == null
                  ? 'auto'
                  : String(settings.bandwidth_hz)
              }
              disabled={controlsDisabled}
              onValueChange={(value) =>
                updateSettings({
                  bandwidth_hz: value === 'auto' ? null : Number(value),
                })
              }
            >
              <SelectTrigger id="bandwidth" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent position="popper">
                <SelectItem value="auto">
                  Auto ({formatBandwidth(defaultBandwidth)})
                </SelectItem>
                {bandwidthOptions.map((bandwidth) => (
                  <SelectItem key={bandwidth} value={String(bandwidth)}>
                    {formatBandwidth(bandwidth)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

          {config.modulation === 'wfm' && (
            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="deemphasis">FM de-emphasis</Label>
              <Select
                value={
                  settings.deemphasis_us == null
                    ? 'off'
                    : String(settings.deemphasis_us)
                }
                disabled={controlsDisabled}
                onValueChange={(value) =>
                  updateSettings({
                    deemphasis_us: value === 'off' ? null : Number(value),
                  })
                }
              >
                <SelectTrigger id="deemphasis" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                  <SelectItem value="off">Off</SelectItem>
                  <SelectItem value="50">50 µs · AU / EU</SelectItem>
                  <SelectItem value="75">75 µs · Americas</SelectItem>
                </SelectContent>
              </Select>
            </div>
          )}
        </div>
        <div className="flex items-center justify-between gap-3 rounded-md border border-border/70 px-3 py-2">
          <div className="min-w-0">
            <Label htmlFor="noise-suppression">AI voice noise suppression</Label>
            <p className="text-[10px] leading-snug text-muted-foreground">
              RNNoise for voice modes; disabled for WFM/music.
            </p>
          </div>
          <Button
            id="noise-suppression"
            type="button"
            role="switch"
            aria-checked={settings.noise_suppression}
            aria-label="AI voice noise suppression"
            variant={settings.noise_suppression ? 'default' : 'outline'}
            size="sm"
            disabled={controlsDisabled || config.modulation === 'wfm'}
            onClick={() =>
              updateSettings({
                noise_suppression: !settings.noise_suppression,
              })
            }
          >
            {settings.noise_suppression ? 'On' : 'Off'}
          </Button>
        </div>
        <p className="text-[10px] leading-snug text-muted-foreground">
          {settingsPending
            ? 'Applying reception settings…'
            : 'Changes apply immediately. Squelch uses estimated channel SNR.'}
        </p>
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
