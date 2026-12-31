import { useEffect, useRef, useState } from 'react'
import {
  ChevronDown,
  ChevronUp,
  Play,
  RadioTower,
  Square,
  Volume2,
} from 'lucide-react'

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

const COLLAPSED_STORAGE_KEY = 'rtl-tcp-studio:radio-controls-collapsed'

function findScrollContainer(element: HTMLElement | null): HTMLElement | null {
  let current = element?.parentElement ?? null
  while (current) {
    const { overflowY } = window.getComputedStyle(current)
    if (overflowY === 'auto' || overflowY === 'scroll') return current
    current = current.parentElement
  }
  return null
}

function readCollapsedPreference(): boolean {
  try {
    return window.localStorage.getItem(COLLAPSED_STORAGE_KEY) === 'true'
  } catch {
    return false
  }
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
  const [manuallyCollapsed, setManuallyCollapsed] = useState(
    readCollapsedPreference,
  )
  const [panelInView, setPanelInView] = useState(true)
  const [compactExpanded, setCompactExpanded] = useState(false)
  const controlsRef = useRef<HTMLDivElement>(null)
  const compactBarRef = useRef<HTMLDivElement>(null)
  const showCompactBar =
    manuallyCollapsed || compactExpanded || !panelInView

  useEffect(() => {
    try {
      window.localStorage.setItem(
        COLLAPSED_STORAGE_KEY,
        String(manuallyCollapsed),
      )
    } catch {
      // Persisting the preference is optional when storage is unavailable.
    }
  }, [manuallyCollapsed])

  useEffect(() => {
    if (manuallyCollapsed) return

    const target = controlsRef.current
    if (!target || typeof IntersectionObserver === 'undefined') return

    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!compactExpanded) setPanelInView(entry.isIntersecting)
      },
      {
        root: findScrollContainer(target),
        threshold: 0,
      },
    )
    observer.observe(target)
    return () => observer.disconnect()
  }, [compactExpanded, manuallyCollapsed])

  useEffect(() => {
    const controls = controlsRef.current
    if (!controls) return
    if (!compactExpanded) {
      controls.style.removeProperty('top')
      return
    }

    const bar = compactBarRef.current
    if (!bar) return
    const updateStickyTop = () => {
      const scrollRoot = findScrollContainer(controls)
      const rootTop = scrollRoot?.getBoundingClientRect().top ?? 0
      controls.style.top = `${Math.max(0, bar.getBoundingClientRect().bottom - rootTop)}px`
    }
    updateStickyTop()
    const observer = new ResizeObserver(updateStickyTop)
    observer.observe(bar)
    return () => {
      observer.disconnect()
      controls.style.removeProperty('top')
    }
  }, [compactExpanded, showCompactBar])

  const collapseControls = () => {
    if (compactExpanded) {
      setCompactExpanded(false)
      return
    }
    setManuallyCollapsed(true)
  }

  const toggleCompactControls = () => {
    if (compactExpanded) {
      setCompactExpanded(false)
      return
    }

    const scrollRoot = findScrollContainer(controlsRef.current)
    if (manuallyCollapsed && (scrollRoot?.scrollTop ?? 0) === 0) {
      setManuallyCollapsed(false)
      setPanelInView(true)
      return
    }
    if (manuallyCollapsed) setManuallyCollapsed(false)
    setPanelInView(false)
    setCompactExpanded(true)
  }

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

      <div className="pointer-events-none sticky top-0 z-30 -mb-4 h-0">
        {showCompactBar && (
          <div
            ref={compactBarRef}
            data-radio-compact-bar
            className="pointer-events-auto -mx-4 flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-border bg-background/95 px-4 py-2 shadow-lg backdrop-blur sm:-mx-6 sm:px-6"
          >
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <span className="font-mono text-sm font-semibold text-primary">
                {formatFrequency(config.frequency_hz)}
              </span>
              <Badge
                variant="outline"
                className="border-primary/30 bg-primary/10 font-mono text-primary"
              >
                {modulation.label}
              </Badge>
              <span className="text-xs text-muted-foreground">
                {audio.playing ? 'Audio playing' : 'Audio paused'}
              </span>
            </div>
            <div className="ml-auto flex flex-wrap items-center gap-2">
              <div className="flex items-center gap-2">
                <Volume2 className="size-4 text-muted-foreground" aria-hidden="true" />
                <Slider
                  aria-label="Audio volume (compact)"
                  min={0}
                  max={100}
                  step={1}
                  value={[Math.round(audio.volume * 100)]}
                  onValueChange={([value]) => {
                    if (value != null) audio.setVolume(value / 100)
                  }}
                  className="w-24 sm:w-28"
                />
                <span className="w-8 text-right font-mono text-[11px] text-muted-foreground">
                  {Math.round(audio.volume * 100)}%
                </span>
              </div>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={!sdrEnabled}
                onClick={() => void audio.togglePlaying()}
              >
                {audio.playing ? <Square /> : <Play />}
                {audio.playing ? 'Stop' : 'Play'}
              </Button>
              <Button
                type="button"
                data-radio-compact-toggle="true"
                size="icon-sm"
                variant="outline"
                aria-controls="radio-full-controls"
                aria-expanded={compactExpanded || (!manuallyCollapsed && panelInView)}
                aria-label={
                  compactExpanded
                    ? 'Collapse tuner and audio controls'
                    : 'Expand tuner and audio controls'
                }
                title={
                  compactExpanded
                    ? 'Collapse tuner and audio controls'
                    : 'Expand tuner and audio controls'
                }
                onClick={toggleCompactControls}
              >
                {compactExpanded ? (
                  <ChevronUp aria-hidden="true" />
                ) : (
                  <ChevronDown aria-hidden="true" />
                )}
              </Button>
            </div>
          </div>
        )}
      </div>

      <div
        id="radio-full-controls"
        ref={controlsRef}
        data-radio-controls
        hidden={manuallyCollapsed}
        className={`z-20 scroll-mt-4 ${
          compactExpanded
            ? 'sticky -mx-4 bg-background px-4 shadow-2xl sm:-mx-6 sm:px-6'
            : ''
        }`}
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
              <div className="flex items-center gap-2">
                <Badge
                  variant="outline"
                  className="border-primary/30 bg-primary/10 font-mono text-primary"
                >
                  {modulation.label}
                </Badge>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  aria-controls="radio-full-controls"
                  aria-expanded={!manuallyCollapsed}
                  aria-label="Collapse tuner and audio controls"
                  onClick={collapseControls}
                >
                  <ChevronUp aria-hidden="true" />
                  Collapse
                </Button>
              </div>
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
