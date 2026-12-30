import { useMemo, useState } from 'react'
import { RadioTower } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import {
  MAX_FREQUENCY_HZ,
  MIN_FREQUENCY_HZ,
  formatFrequency,
  formatSpan,
} from '../radio-options'
import { ReceiverNotice } from '../ReceiverNotice'
import { useReceiverConnection } from '../useReceiverConnection'
import type {
  Modulation,
  RadioConfig,
  RadioSettings,
} from '../types'
import { SpectrumCanvas } from './SpectrumCanvas'
import { TunerControls } from './TunerControls'

interface SpectrumModuleProps {
  config: RadioConfig
  settings: RadioSettings
  sdrEnabled: boolean
  onRetryReceiver: () => void
  retryingReceiver: boolean
  onTune: (config: RadioConfig) => Promise<void>
  onModulationChange: (modulation: Modulation) => Promise<void>
  onSettingsChange: (settings: RadioSettings) => Promise<void>
}

export function SpectrumModule({
  config,
  settings,
  sdrEnabled,
  onRetryReceiver,
  retryingReceiver,
  onTune,
  onModulationChange,
  onSettingsChange,
}: SpectrumModuleProps) {
  const connection = useReceiverConnection()
  const frame = connection.spectrum
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const receiverIssue = connection.receiver?.issue ?? null
  const displayError = errorMessage ?? connection.streamError

  const peakFrequency = useMemo(() => {
    if (!frame || frame.bins.length === 0) return null
    let peakIndex = 0
    for (let index = 1; index < frame.bins.length; index += 1) {
      if (frame.bins[index] > frame.bins[peakIndex]) peakIndex = index
    }
    return (
      frame.center_hz +
      (peakIndex - (frame.bins.length - 1) / 2) * frame.bin_width_hz
    )
  }, [frame])

  const tuneToFrequency = async (frequencyHz: number) => {
    const rounded = Math.round(frequencyHz / 1_000) * 1_000
    const clamped = Math.min(
      MAX_FREQUENCY_HZ,
      Math.max(MIN_FREQUENCY_HZ, rounded),
    )
    try {
      await onTune({ ...config, frequency_hz: clamped })
      setErrorMessage(null)
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : 'The receiver could not tune.',
      )
    }
  }

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-1 flex-col gap-4 p-4 sm:p-6">
      <ReceiverNotice
        issue={receiverIssue}
        onRetry={onRetryReceiver}
        retrying={retryingReceiver}
      />
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold tracking-tight">Full spectrum</h2>
          <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
            Live FFT and waterfall from the tuner. Spectrum keeps its own
            frequency and reception settings, separate from Radio. One RTL-SDR
            shows a 1.2 MHz slice at a time; tune the centre frequency to explore
            more of the RF spectrum.
          </p>
        </div>
        <div className="text-right">
          <p className="text-[10px] tracking-wide text-muted-foreground uppercase">
            Centre frequency
          </p>
          <p className="font-mono text-xl font-semibold text-primary">
            {formatFrequency(config.frequency_hz)}
          </p>
        </div>
      </div>

      {!sdrEnabled && (
        <p role="alert" className="text-xs text-destructive">
          Start the backend without RADAR_DISABLE_SDR to use the receiver.
        </p>
      )}

      <Card className="bg-card/80">
        <CardHeader>
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div>
              <CardTitle>RF spectrum</CardTitle>
              <CardDescription>
                {frame
                  ? `${formatSpan(frame.sample_rate_hz)} · ${formatFrequency(frame.bin_width_hz)} per display bin`
                  : 'Waiting for the first FFT frame from the receiver.'}
              </CardDescription>
            </div>
            {peakFrequency != null && (
              <Badge variant="outline" className="font-mono text-primary">
                Peak {formatFrequency(peakFrequency)}
              </Badge>
            )}
          </div>
        </CardHeader>
        <CardContent className="space-y-2">
          <SpectrumCanvas
            frame={frame}
            onFrequencySelect={(frequencyHz) => void tuneToFrequency(frequencyHz)}
          />
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
            <span>Click the spectrum to retune. The newest waterfall row is at the top.</span>
            <span className="inline-flex items-center gap-1.5">
              <RadioTower className="size-3.5" aria-hidden="true" />
              Newest samples at the top
            </span>
          </div>
          {displayError && (
            <p role="alert" className="text-xs text-destructive">
              {displayError}
            </p>
          )}
        </CardContent>
      </Card>

      <Card className="bg-card/80">
        <CardHeader>
          <CardTitle>Tune the receiver</CardTitle>
          <CardDescription>
            Changing the frequency replaces the 1.2 MHz window shown above.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <TunerControls
            key={config.frequency_hz}
            config={config}
            settings={settings}
            disabled={!sdrEnabled}
            onTune={onTune}
            onModulationChange={onModulationChange}
            onSettingsChange={onSettingsChange}
          />
        </CardContent>
      </Card>
    </div>
  )
}
