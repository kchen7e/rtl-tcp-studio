import { useEffect, useState } from 'react'
import { Activity, Info, Radar, RadioTower, Ship } from 'lucide-react'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { ClientSessionGate } from './ClientSessionGate'
import {
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@/components/ui/tabs'
import {
  activateMaritime,
  activateRadar,
  retryReceiver,
  setRadioModulation,
  setRadioSettings as updateRadioSettings,
  setSpectrumSettings,
  tuneRadio,
  tuneSpectrum,
} from './api'
import { LocationControl } from './LocationControl'
import { FlightModule } from './modules/FlightModule'
import { MaritimeModule } from './modules/MaritimeModule'
import { RadioModule } from './modules/RadioModule'
import { DEFAULT_RADIO_CONFIG } from './modules/radio-config'
import { SpectrumModule } from './modules/SpectrumModule'
import { DEFAULT_SPECTRUM_CONFIG } from './modules/spectrum-config'
import {
  formatFrequency,
  getModulationOption,
} from './radio-options'
import type {
  Modulation,
  RadioConfig,
  RadioModuleState,
  RadioSettings,
  ReceiverMode,
  ReceiverStatus,
  SpectrumConfig,
  SpectrumModuleState,
  SpectrumSettings,
} from './types'
import { useObserverLocation } from './useObserverLocation'
import {
  ReceiverConnectionContext,
  useReceiverConnection,
  useReceiverConnectionController,
} from './useReceiverConnection'

const DEFAULT_RADIO_SETTINGS: RadioSettings = {
  gain_tenths_db: null,
  squelch_db: null,
  bandwidth_hz: null,
  deemphasis_us: 50,
  noise_suppression: false,
}

const FLIGHT_1090_DETAIL =
  '1,090 MHz · PPM (pulse-position modulation) · 2.0 MSPS (megasamples per second) · manual gain 49.6 dB · ADS-B DF17/DF18 · Mode S DF4/DF5/DF11/DF20/DF21'

const MARITIME_AIS_DETAIL =
  '162.000 MHz centre · 2.4 MSPS (megasamples per second) · AIS (Automatic Identification System) channels A and B at 161.975 and 162.025 MHz · 9,600 bit/s GMSK (Gaussian minimum shift keying) · automatic gain'

type ModuleId = 'flight' | 'maritime' | 'radio' | 'spectrum'

function moduleForMode(mode: ReceiverMode): ModuleId {
  if (mode === 'radio') return 'radio'
  if (mode === 'spectrum') return 'spectrum'
  if (mode === 'maritime') return 'maritime'
  return 'flight'
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : 'The receiver could not switch mode.'
}

function ReceiverApp() {
  const connection = useReceiverConnection()
  const { subscribe } = connection
  const initialStatus = connection.receiver?.status ?? null
  const [activeModule, setActiveModule] = useState<ModuleId>(() =>
    moduleForMode(initialStatus?.mode ?? 'radar'),
  )
  const [receiverStatus, setReceiverStatus] =
    useState<ReceiverStatus | null>(initialStatus)
  const [radioModule, setRadioModule] = useState<RadioModuleState>(
    initialStatus?.modules?.radio ?? {
      config: initialStatus?.radio ?? DEFAULT_RADIO_CONFIG,
      settings: initialStatus?.settings ?? DEFAULT_RADIO_SETTINGS,
    },
  )
  const [spectrumModule, setSpectrumModule] = useState<SpectrumModuleState>(
    initialStatus?.modules?.spectrum ?? {
      config: DEFAULT_SPECTRUM_CONFIG,
      settings: { gain_tenths_db: null },
    },
  )
  const [switching, setSwitching] = useState(false)
  const [retryingReceiver, setRetryingReceiver] = useState(false)
  const [switchError, setSwitchError] = useState<string | null>(null)
  const observerLocation = useObserverLocation()

  useEffect(() => {
    subscribe(activeModule)
  }, [activeModule, subscribe])

  const applyStatus = (status: ReceiverStatus) => {
    setReceiverStatus(status)
    setRadioModule(status.modules.radio)
    setSpectrumModule(status.modules.spectrum)
  }

  const handleRadioTune = async (nextConfig: RadioConfig) => {
    applyStatus(await tuneRadio(nextConfig))
  }

  const handleSpectrumTune = async (nextConfig: SpectrumConfig) => {
    applyStatus(await tuneSpectrum(nextConfig))
  }

  const handleSpectrumSettingsChange = async (
    settings: SpectrumSettings,
  ) => {
    applyStatus(await setSpectrumSettings(settings))
  }

  const handleRetryReceiver = async () => {
    if (retryingReceiver) return
    setSwitchError(null)
    setRetryingReceiver(true)
    try {
      applyStatus(await retryReceiver())
    } catch (error) {
      setSwitchError(errorText(error))
    } finally {
      setRetryingReceiver(false)
    }
  }

  const handleModulationChange = async (modulation: Modulation) => {
    applyStatus(await setRadioModulation(modulation))
  }

  const handleSettingsChange = async (settings: RadioSettings) => {
    applyStatus(await updateRadioSettings(settings))
  }

  const handleModuleChange = async (value: string) => {
    const nextModule = value as ModuleId
    if (nextModule === activeModule || switching) return

    setSwitchError(null)

    if (
      (nextModule === 'flight' && receiverStatus?.mode === 'radar') ||
      (nextModule === 'maritime' && receiverStatus?.mode === 'maritime')
    ) {
      setActiveModule(nextModule)
      return
    }

    setSwitching(true)
    try {
      const status =
        nextModule === 'flight'
          ? await activateRadar()
          : nextModule === 'maritime'
            ? await activateMaritime()
            : nextModule === 'spectrum'
              ? await tuneSpectrum(spectrumModule.config)
              : await tuneRadio(radioModule.config)
      applyStatus(status)
      setActiveModule(nextModule)
    } catch (error) {
      setSwitchError(errorText(error))
    } finally {
      setSwitching(false)
    }
  }

  const sdrEnabled = receiverStatus?.sdr_enabled ?? false
  const flightTrackingLabel = receiverStatus?.tracking.name ?? '1090 MHz'
  const headerStatus = switching
    ? 'Switching…'
    : activeModule === 'flight'
      ? flightTrackingLabel
      : activeModule === 'maritime'
        ? 'AIS · channels A/B'
        : activeModule === 'spectrum'
          ? `Spectrum · ${formatFrequency(spectrumModule.config.frequency_hz)}`
          : `${getModulationOption(radioModule.config.modulation).label} · ${formatFrequency(radioModule.config.frequency_hz)}`
  const receiverDetail =
    activeModule === 'flight'
      ? FLIGHT_1090_DETAIL
      : activeModule === 'maritime'
        ? MARITIME_AIS_DETAIL
        : null

  return (
    <Tabs
      value={activeModule}
      onValueChange={(value) => void handleModuleChange(value)}
      className="flex h-dvh min-w-[320px] flex-col gap-0 overflow-hidden bg-background text-foreground max-lg:h-auto max-lg:min-h-dvh max-lg:overflow-visible"
    >
      <header className="flex flex-none flex-wrap items-center gap-x-5 gap-y-2 border-b border-border bg-[#0b1324] px-5 py-2.5 max-sm:px-3">
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="grid size-9 flex-none place-items-center rounded-[10px] bg-primary/12 max-sm:size-8">
            <RadioTower className="size-5 text-primary max-sm:size-[18px]" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <h1 className="text-[17px] leading-tight font-semibold tracking-[-0.01em] text-slate-50 max-sm:text-[15px]">
              RTL-TCP Studio
            </h1>
            <p className="text-[11px] leading-snug text-muted-foreground max-sm:text-[10px]">
              ADS-B radar · AIS maritime · FM/AM radio · RF spectrum
            </p>
          </div>
        </div>

        <TabsList className="order-3 h-9 w-full bg-muted p-1 sm:order-none sm:w-auto">
          <TabsTrigger value="flight" disabled={switching} className="gap-1 px-2 text-[11px] sm:gap-1.5 sm:px-3 sm:text-sm">
            <Radar className="hidden sm:block" aria-hidden="true" />
            Flight
          </TabsTrigger>
          <TabsTrigger value="maritime" disabled={switching} className="gap-1 px-2 text-[11px] sm:gap-1.5 sm:px-3 sm:text-sm">
            <Ship className="hidden sm:block" aria-hidden="true" />
            Maritime
          </TabsTrigger>
          <TabsTrigger value="radio" disabled={switching} className="gap-1 px-2 text-[11px] sm:gap-1.5 sm:px-3 sm:text-sm">
            <RadioTower className="hidden sm:block" aria-hidden="true" />
            Radio
          </TabsTrigger>
          <TabsTrigger value="spectrum" disabled={switching} className="gap-1 px-2 text-[11px] sm:gap-1.5 sm:px-3 sm:text-sm">
            <Activity className="hidden sm:block" aria-hidden="true" />
            Spectrum
          </TabsTrigger>
        </TabsList>

        <div className="order-2 ml-auto flex max-w-[62vw] flex-none flex-col items-end gap-1 sm:order-none sm:max-w-[52vw]">
          <div className="flex items-center gap-1.5">
            <LocationControl controller={observerLocation} />
            <Badge
              variant="outline"
              className="max-w-[52vw] truncate border-primary/30 bg-primary/10 font-mono text-primary"
            >
              {headerStatus}
            </Badge>
            {receiverDetail && !switching && (
              <span className="group relative inline-flex">
                <button
                  type="button"
                  className="inline-flex size-5 items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-primary/10 hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  aria-label={
                    activeModule === 'maritime'
                      ? 'Show AIS receiver details'
                      : 'Show 1090 MHz receiver details'
                  }
                  aria-describedby="receiver-details"
                >
                  <Info className="size-3.5" aria-hidden="true" />
                </button>
                <span
                  id="receiver-details"
                  role="tooltip"
                  className="pointer-events-none invisible absolute top-full right-0 z-50 mt-2 w-max max-w-[min(90vw,34rem)] rounded-md border border-border bg-[#111c33] px-3 py-2 text-left text-[11px] leading-snug font-normal text-muted-foreground opacity-0 shadow-xl transition-opacity group-hover:visible group-hover:opacity-100 group-focus-within:visible group-focus-within:opacity-100"
                >
                  {receiverDetail}
                </span>
              </span>
            )}
          </div>
        </div>
      </header>

      {switchError && (
        <div className="flex-none px-4 pt-3 sm:px-6">
          <Alert variant="destructive">
            <AlertTitle>Receiver switch failed</AlertTitle>
            <AlertDescription>{switchError}</AlertDescription>
          </Alert>
        </div>
      )}

      <TabsContent
        value="flight"
        className="m-0 flex min-h-0 flex-1 flex-col overflow-hidden"
      >
        <FlightModule
          observer={observerLocation.location}
          onRetryReceiver={() => void handleRetryReceiver()}
          retryingReceiver={retryingReceiver}
        />
      </TabsContent>

      <TabsContent
        value="maritime"
        className="m-0 flex min-h-0 flex-1 flex-col overflow-y-auto"
      >
        <MaritimeModule
          observer={observerLocation.location}
          sdrEnabled={sdrEnabled}
          onRetryReceiver={() => void handleRetryReceiver()}
          retryingReceiver={retryingReceiver}
        />
      </TabsContent>

      <TabsContent
        value="radio"
        className="m-0 flex min-h-0 flex-1 flex-col overflow-y-auto"
      >
        <RadioModule
          config={radioModule.config}
          settings={radioModule.settings}
          sdrEnabled={sdrEnabled}
          onRetryReceiver={() => void handleRetryReceiver()}
          retryingReceiver={retryingReceiver}
          onTune={handleRadioTune}
          onModulationChange={handleModulationChange}
          onSettingsChange={handleSettingsChange}
        />
      </TabsContent>

      <TabsContent
        value="spectrum"
        className="m-0 flex min-h-0 flex-1 flex-col overflow-y-auto"
      >
        <SpectrumModule
          config={spectrumModule.config}
          settings={spectrumModule.settings}
          sdrEnabled={sdrEnabled}
          onRetryReceiver={() => void handleRetryReceiver()}
          retryingReceiver={retryingReceiver}
          onTune={handleSpectrumTune}
          onSettingsChange={handleSpectrumSettingsChange}
        />
      </TabsContent>

    </Tabs>
  )
}

function App() {
  const connection = useReceiverConnectionController()
  if (connection.status !== 'active') {
    return (
      <ClientSessionGate
        status={connection.status}
        onRetry={connection.retry}
      />
    )
  }

  return (
    <ReceiverConnectionContext.Provider value={connection}>
      <ReceiverApp />
    </ReceiverConnectionContext.Provider>
  )
}

export default App
