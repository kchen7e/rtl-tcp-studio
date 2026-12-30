import { Play, RadioTower, Square } from 'lucide-react'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Label } from '@/components/ui/label'
import { Slider } from '@/components/ui/slider'
import { formatFrequency, getModulationOption } from '../radio-options'
import { ReceiverNotice } from '../ReceiverNotice'
import { useReceiverConnection } from '../useReceiverConnection'
import type { Modulation, RadioConfig, RadioSettings } from '../types'
import { DirectoryModule } from './DirectoryModule'
import { TunerControls } from './TunerControls'
import { useRadioAudio } from './useRadioAudio'

interface RadioModuleProps {
  config: RadioConfig
  settings: RadioSettings
  sdrEnabled: boolean
  onRetryReceiver: () => void
  retryingReceiver: boolean
  onTune: (config: RadioConfig) => Promise<void>
  onModulationChange: (modulation: Modulation) => Promise<void>
  onSettingsChange: (settings: RadioSettings) => Promise<void>
}

export function RadioModule({
  config,
  settings,
  sdrEnabled,
  onRetryReceiver,
  retryingReceiver,
  onTune,
  onModulationChange,
  onSettingsChange,
}: RadioModuleProps) {
  const audio = useRadioAudio()
  const connection = useReceiverConnection()
  const receiverIssue = connection.receiver?.issue ?? null
  const modulation = getModulationOption(config.modulation)

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-1 flex-col gap-4 p-4 sm:p-6">
      <ReceiverNotice
        issue={receiverIssue}
        onRetry={onRetryReceiver}
        retrying={retryingReceiver}
      />
      <Alert className="border-primary/20 bg-primary/5">
        <RadioTower aria-hidden="true" />
        <AlertTitle>One tuner, exclusive modes</AlertTitle>
        <AlertDescription>
          Flight, Maritime, Radio and Spectrum share one RTL-SDR. Radio and
          Spectrum keep separate frequencies and reception settings; switching
          retunes the receiver to the active module.
        </AlertDescription>
      </Alert>

      {!sdrEnabled && (
        <Alert variant="destructive">
          <RadioTower aria-hidden="true" />
          <AlertTitle>SDR worker disabled</AlertTitle>
          <AlertDescription>
            Start the backend without RADAR_DISABLE_SDR to use the tuner.
          </AlertDescription>
        </Alert>
      )}

      <div
        data-radio-controls
        className="z-20 lg:sticky lg:top-0 lg:-mx-6 lg:border-b lg:border-border lg:bg-background lg:px-6 lg:pt-4 lg:pb-3"
      >
        <div className="grid gap-4 lg:grid-cols-[minmax(0,1.25fr)_minmax(280px,0.75fr)]">
        <Card className="bg-card/80">
          <CardHeader>
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <CardTitle>Tuner</CardTitle>
                <CardDescription>
                  Enter a frequency; modulation changes apply immediately.
                </CardDescription>
              </div>
              <Badge
                variant="outline"
                className="border-primary/30 bg-primary/10 font-mono text-primary"
              >
                {modulation.label}
              </Badge>
            </div>
          </CardHeader>
          <CardContent className="space-y-5">
            <div className="font-mono text-3xl font-semibold tracking-tight text-primary sm:text-4xl">
              {formatFrequency(config.frequency_hz)}
            </div>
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

        <Card className="bg-card/80">
          <CardHeader>
            <CardTitle>Audio</CardTitle>
            <CardDescription>
              Demodulated in Rust and streamed directly to this browser.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-5">
            <div className="flex flex-wrap items-center gap-3">
              <Button
                size="lg"
                disabled={!sdrEnabled}
                onClick={() => void audio.togglePlaying()}
              >
                {audio.playing ? <Square /> : <Play />}
                {audio.playing ? 'Stop audio' : 'Play audio'}
              </Button>
              <span className="text-xs text-muted-foreground">
                {audio.playing ? 'Streaming…' : 'Paused'}
              </span>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between text-xs">
                <Label htmlFor="volume">Volume</Label>
                <span className="font-mono text-muted-foreground">
                  {Math.round(audio.volume * 100)}%
                </span>
              </div>
              <Slider
                id="volume"
                aria-label="Audio volume"
                min={0}
                max={100}
                step={1}
                value={[Math.round(audio.volume * 100)]}
                onValueChange={([value]) => {
                  if (value != null) audio.setVolume(value / 100)
                }}
              />
            </div>

            {audio.errorMessage && (
              <p role="alert" className="text-xs text-destructive">
                {audio.errorMessage}
              </p>
            )}

            <p className="text-xs leading-relaxed text-muted-foreground">
              Audio is mono 48 kHz PCM. Browsers require a click before playback can
              start. Volume is applied locally in the browser.
            </p>
          </CardContent>
          </Card>
        </div>
      </div>

      <p className="text-xs leading-relaxed text-muted-foreground">
        Available modes: WFM, NFM, AM, USB, LSB, CW and analogue PM. Reception
        depends on the dongle, antenna and band. A standard R820T tuner covers
        roughly 24–1766 MHz; HF and medium-wave reception needs an RTL-SDR with
        an HF upconverter or direct-sampling support.
      </p>

      <div className="mt-2 border-t border-border pt-5">
        <DirectoryModule config={config} sdrEnabled={sdrEnabled} onTune={onTune} />
      </div>
    </div>
  )
}
