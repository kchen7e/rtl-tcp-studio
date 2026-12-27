import { useEffect, useState } from 'react'
import { CircleAlert } from 'lucide-react'

import { Button } from '@/components/ui/button'
import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Card, CardContent } from '@/components/ui/card'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { fetchPlanes } from '../api'
import { AircraftTable } from '../AircraftTable'
import { RadarCanvas } from '../RadarCanvas'
import type { Plane, UnitSystem } from '../types'

const RANGE_OPTIONS_KM = [25, 50, 100, 200]
const REFRESH_INTERVAL_MS = 1000

function isAbortError(error: unknown): boolean {
  return error instanceof DOMException && error.name === 'AbortError'
}

function formatTime(value: Date): string {
  return value.toLocaleTimeString('en-GB', { hour12: false })
}

export function FlightModule() {
  const [planes, setPlanes] = useState<Plane[]>([])
  const [hasLoaded, setHasLoaded] = useState(false)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const [lastUpdated, setLastUpdated] = useState<Date | null>(null)
  const [selectedIcao, setSelectedIcao] = useState<string | null>(null)
  const [rangeKm, setRangeKm] = useState(50)
  const [activeSecs, setActiveSecs] = useState(8)
  const [expirySecs, setExpirySecs] = useState(60)
  const [identityCacheSecs, setIdentityCacheSecs] = useState(300)
  const [unitSystem, setUnitSystem] = useState<UnitSystem>(() => {
    try {
      return window.localStorage.getItem('rtl-adsb.flight.units') === 'metric'
        ? 'metric'
        : 'imperial'
    } catch {
      return 'imperial'
    }
  })

  useEffect(() => {
    let cancelled = false
    let request: AbortController | undefined
    let refreshTimer: number | undefined

    const refresh = async () => {
      request = new AbortController()

      try {
        const data = await fetchPlanes(request.signal)
        if (cancelled) return

        setPlanes(data.planes)
        setActiveSecs(data.active_secs)
        setExpirySecs(data.expiry_secs)
        setIdentityCacheSecs(data.identity_cache_secs)
        setHasLoaded(true)
        setErrorMessage(null)
        setLastUpdated(new Date())
      } catch (caught) {
        if (cancelled || isAbortError(caught)) return
        setErrorMessage('Connection to the radar backend was lost. Retrying…')
      } finally {
        if (!cancelled) {
          refreshTimer = window.setTimeout(() => void refresh(), REFRESH_INTERVAL_MS)
        }
      }
    }

    void refresh()

    return () => {
      cancelled = true
      request?.abort()
      window.clearTimeout(refreshTimer)
    }
  }, [])

  const toggleSelection = (icao: string) => {
    setSelectedIcao((current) => (current === icao ? null : icao))
  }

  const toggleUnits = () => {
    setUnitSystem((current) => {
      const next = current === 'imperial' ? 'metric' : 'imperial'
      try {
        window.localStorage.setItem('rtl-adsb.flight.units', next)
      } catch {
        // Keep the toggle working for this page view without storage access.
      }
      return next
    })
  }

  const statusMessage = hasLoaded
    ? `Tracking ${planes.length} aircraft · 2+ messages · stale after ${activeSecs}s · expires at ${expirySecs}s`
    : 'Scanning aircraft window…'

  return (
    <main className="flex min-h-0 flex-1 flex-col lg:grid lg:grid-cols-[minmax(0,1fr)_clamp(400px,32vw,440px)]">
      <section
        className="relative h-[min(58svh,560px)] min-h-[360px] flex-none overflow-hidden max-sm:h-[min(52svh,480px)] lg:h-auto lg:min-h-0"
        aria-label="Radar scope"
      >
        <RadarCanvas
          planes={planes}
          rangeKm={rangeKm}
          selectedIcao={selectedIcao}
          unitSystem={unitSystem}
        />

        <div className="absolute top-3.5 right-3.5 flex items-center gap-2 rounded-lg border border-border bg-card/85 px-3 py-1.5 text-xs shadow-lg backdrop-blur-md max-sm:top-2.5 max-sm:right-2.5 max-sm:py-1 max-sm:pr-2 max-sm:pl-2.5">
          <label htmlFor="range-select" className="font-semibold">
            Range
          </label>
          <Select
            value={String(rangeKm)}
            onValueChange={(value) => setRangeKm(Number(value))}
          >
            <SelectTrigger
              id="range-select"
              size="sm"
              className="h-7 min-w-[86px] text-xs"
              aria-label="Radar range"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              {RANGE_OPTIONS_KM.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option} km
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      </section>

      <aside className="flex min-h-0 flex-col overflow-y-auto border-t border-border bg-card p-3.5 max-lg:overflow-visible max-sm:p-3 lg:border-t-0 lg:border-l">
        <div className="mb-2.5 flex items-start justify-between gap-3">
          <div>
            <h2 className="text-base leading-tight font-medium text-primary">Traffic</h2>
            <p className="mt-0.5 text-xs leading-snug text-muted-foreground">
              {statusMessage}
            </p>
          </div>
          <div className="flex shrink-0 flex-col items-end gap-1">
            <span className="text-right text-[10px] leading-snug text-muted-foreground">
              {lastUpdated ? `Updated ${formatTime(lastUpdated)}` : 'Waiting'}
            </span>
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={toggleUnits}
              aria-label={
                unitSystem === 'imperial'
                  ? 'Switch altitude and speed to metric units'
                  : 'Switch altitude and speed to imperial units'
              }
            >
              Units: {unitSystem === 'imperial' ? 'Imperial' : 'Metric'}
            </Button>
          </div>
        </div>

        <div className="mb-3 grid grid-cols-2 gap-2">
          <Card size="sm" className="gap-2 bg-[#111c33] ring-border">
            <CardContent>
              <p className="text-[11px] text-muted-foreground">Aircraft</p>
              <p className="mt-0.5 text-[23px] leading-none font-semibold tracking-tight text-slate-50">
                {planes.length}
              </p>
            </CardContent>
          </Card>
          <Card size="sm" className="gap-2 bg-[#111c33] ring-border">
            <CardContent>
              <p className="text-[11px] text-muted-foreground">Expiry</p>
              <p className="mt-0.5 text-[23px] leading-none font-semibold tracking-tight text-slate-50">
                {expirySecs}
                <span className="ml-1 text-xs font-normal text-muted-foreground">s</span>
              </p>
              <p className="text-[10px] leading-snug text-muted-foreground">
                stale after {activeSecs}s
              </p>
            </CardContent>
          </Card>
        </div>
        <p className="-mt-1.5 mb-2 text-[10px] leading-snug text-muted-foreground">
          Callsign and squawk identity cache: {Math.round(identityCacheSecs / 60)} min
        </p>

        {errorMessage && (
          <Alert variant="destructive" className="mb-2.5">
            <CircleAlert aria-hidden="true" />
            <AlertTitle>Backend unavailable</AlertTitle>
            <AlertDescription>{errorMessage}</AlertDescription>
          </Alert>
        )}

        <AircraftTable
          planes={planes}
          selectedIcao={selectedIcao}
          hasLoaded={hasLoaded}
          unitSystem={unitSystem}
          onSelect={toggleSelection}
        />
      </aside>
    </main>
  )
}
