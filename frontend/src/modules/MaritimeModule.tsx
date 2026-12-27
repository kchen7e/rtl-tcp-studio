import { useEffect, useMemo, useState } from 'react'
import { CircleAlert, Ship } from 'lucide-react'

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
import { RadarCanvas } from '../RadarCanvas'
import { ReceiverNotice } from '../ReceiverNotice'
import { vesselRadarPlot } from '../maritime-radar'
import { maritimeReferences } from '../radar-geometry'
import { VesselDetails, VesselTable } from '../VesselTable'
import type {
  ObserverLocation,
  ReceiverIssue,
  VesselsResponse,
} from '../types'

const RANGE_OPTIONS_KM = [25, 50, 100, 200]

function formatTime(value: Date): string {
  return value.toLocaleTimeString('en-GB', { hour12: false })
}

function formatDuration(seconds: number): string {
  if (seconds >= 60 && seconds % 60 === 0) return `${seconds / 60} min`
  return `${seconds} s`
}

function MetricCard({ label, value }: { label: string; value: number }) {
  return (
    <Card size="sm" className="gap-2 bg-[#111c33] ring-border">
      <CardContent>
        <p className="text-[11px] text-muted-foreground">{label}</p>
        <p className="mt-0.5 text-[23px] leading-none font-semibold tracking-tight text-slate-50 tabular-nums">
          {value}
        </p>
      </CardContent>
    </Card>
  )
}

export function MaritimeModule({
  observer,
  sdrEnabled,
}: {
  observer: ObserverLocation
  sdrEnabled: boolean
}) {
  const [snapshot, setSnapshot] = useState<VesselsResponse | null>(null)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const [receiverIssue, setReceiverIssue] = useState<ReceiverIssue | null>(null)
  const [lastUpdated, setLastUpdated] = useState<Date | null>(null)
  const [selectedMmsi, setSelectedMmsi] = useState<number | null>(null)
  const [rangeKm, setRangeKm] = useState(50)

  useEffect(() => {
    let cancelled = false
    const source = new EventSource('/api/maritime/vessels/stream')
    source.onopen = () => {
      if (!cancelled) setErrorMessage(null)
    }
    source.onmessage = (event) => {
      if (cancelled) return
      try {
        const data = JSON.parse(event.data) as VesselsResponse
        setSnapshot(data)
        setReceiverIssue(data.receiver?.issue ?? null)
        setErrorMessage(null)
        setLastUpdated(new Date())
      } catch {
        setErrorMessage('The AIS stream sent an invalid update.')
      }
    }
    source.onerror = () => {
      if (!cancelled) {
        setErrorMessage('Connection to the AIS stream was lost. Retrying…')
      }
    }

    return () => {
      cancelled = true
      source.close()
    }
  }, [])

  const vessels = snapshot?.vessels ?? []
  const vesselCount = vessels.filter((vessel) => vessel.kind === 'vessel').length
  const aidCount = vessels.filter(
    (vessel) => vessel.kind === 'aid_to_navigation',
  ).length
  const underwayCount = vessels.filter(
    (vessel) =>
      vessel.kind === 'vessel' &&
      (vessel.speed_over_ground_knots ?? 0) >= 0.5,
  ).length
  const radarPlot = vesselRadarPlot(vessels, selectedMmsi)
  const references = useMemo(() => maritimeReferences(observer), [observer])
  const hasPositioned = vessels.some(
    (vessel) => vessel.latitude != null && vessel.longitude != null,
  )
  const selectedVessel =
    selectedMmsi != null
      ? (vessels.find((vessel) => vessel.mmsi === selectedMmsi) ?? null)
      : null
  const statusMessage = snapshot
    ? `Tracking ${snapshot.count} AIS contacts · stale after ${formatDuration(snapshot.active_secs)} · expires at ${formatDuration(snapshot.expiry_secs)}`
    : 'Listening for AIS on VHF…'

  const toggleSelection = (mmsi: number) => {
    setSelectedMmsi((current) => (current === mmsi ? null : mmsi))
  }

  return (
    <main className="mx-auto flex w-full max-w-7xl flex-1 flex-col gap-4 p-4 sm:p-6">
      <ReceiverNotice issue={receiverIssue} />
      <Alert className="border-primary/20 bg-primary/5">
        <Ship aria-hidden="true" />
        <AlertTitle>One tuner, exclusive modes</AlertTitle>
        <AlertDescription>
          Maritime listens to AIS on VHF. Selecting it pauses Flight or Radio
          reception, and selecting either of those pauses AIS.
        </AlertDescription>
      </Alert>

      {!sdrEnabled && (
        <Alert variant="destructive">
          <Ship aria-hidden="true" />
          <AlertTitle>SDR worker disabled</AlertTitle>
          <AlertDescription>
            Start the backend without RADAR_DISABLE_SDR to use the tuner.
          </AlertDescription>
        </Alert>
      )}

      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-base leading-tight font-medium text-primary">
            AIS traffic
          </h2>
          <p className="mt-0.5 text-xs leading-snug text-muted-foreground">
            {statusMessage}
          </p>
        </div>
        <span className="text-right text-[10px] leading-snug text-muted-foreground">
          {lastUpdated ? `Updated ${formatTime(lastUpdated)}` : 'Waiting'}
        </span>
      </div>

      <div className="grid grid-cols-2 gap-2 lg:grid-cols-4">
        <MetricCard label="AIS contacts" value={vessels.length} />
        <MetricCard label="Vessels" value={vesselCount} />
        <MetricCard label="Under way" value={underwayCount} />
        <MetricCard label="Aids to navigation" value={aidCount} />
      </div>

      {errorMessage && (
        <Alert variant="destructive">
          <CircleAlert aria-hidden="true" />
          <AlertTitle>AIS stream unavailable</AlertTitle>
          <AlertDescription>{errorMessage}</AlertDescription>
        </Alert>
      )}

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_clamp(320px,30vw,400px)]">
        <section
          aria-label="AIS radar scope"
          className="relative h-[min(52svh,520px)] min-h-85 overflow-hidden rounded-xl border border-border bg-[#070d19] lg:h-auto lg:min-h-[420px]"
        >
          <RadarCanvas
            plot={radarPlot}
            rangeKm={rangeKm}
            origin={observer}
            references={references}
            ariaLabel="AIS radar display showing detected vessels and aids to navigation relative to your receiver location"
          />

          <div className="absolute top-3.5 right-3.5 flex items-center gap-2 rounded-lg border border-border bg-card/85 px-3 py-1.5 text-xs shadow-lg backdrop-blur-md max-sm:top-2.5 max-sm:right-2.5 max-sm:py-1 max-sm:pr-2 max-sm:pl-2.5">
            <label htmlFor="maritime-range-select" className="font-semibold">
              Range
            </label>
            <Select
              value={String(rangeKm)}
              onValueChange={(value) => setRangeKm(Number(value))}
            >
              <SelectTrigger
                id="maritime-range-select"
                size="sm"
                className="h-7 min-w-[86px] text-xs"
                aria-label="AIS radar range"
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

          {!hasPositioned && (
            <div className="pointer-events-none absolute inset-0 grid place-items-center px-6 text-center text-xs leading-relaxed text-muted-foreground">
              <p>
                {snapshot
                  ? 'No positioned AIS contacts yet. Only contacts reporting a valid position appear here.'
                  : 'Listening for AIS…'}
              </p>
            </div>
          )}

          <div className="pointer-events-none absolute bottom-3 left-3 hidden items-center gap-3 rounded-md border border-border/70 bg-[#070d19]/85 px-2 py-1 text-[10px] text-muted-foreground sm:flex">
            <span className="flex items-center gap-1.5">
              <span className="size-2 rounded-full bg-teal-400" />
              Vessel
            </span>
            <span className="flex items-center gap-1.5">
              <span className="size-2 rotate-45 bg-purple-400" />
              Aid to navigation
            </span>
            <span className="flex items-center gap-1.5">
              <span className="size-2 rounded-full bg-yellow-400" />
              Selected
            </span>
          </div>
        </section>

        <aside className="flex min-h-[280px] flex-col lg:min-h-0">
          {selectedVessel ? (
            <VesselDetails vessel={selectedVessel} />
          ) : (
            <div className="flex flex-1 flex-col items-center justify-center rounded-lg border border-dashed border-border bg-[#111c33]/50 px-5 py-8 text-center">
              <p className="text-sm font-medium">Contact details</p>
              <p className="mt-1 max-w-xs text-xs leading-relaxed text-muted-foreground">
                Select a vessel or aid to navigation in the table to highlight
                it on the radar and show its AIS details here.
              </p>
            </div>
          )}
        </aside>
      </div>

      <VesselTable
        vessels={vessels}
        hasLoaded={snapshot !== null}
        selectedMmsi={selectedMmsi}
        onSelect={toggleSelection}
      />

      <p className="text-xs leading-relaxed text-muted-foreground">
        AIS uses VHF line-of-sight propagation. Range depends on antenna height,
        terrain and the transmitting station, so contacts typically improve near
        the coast and on the water.
      </p>
    </main>
  )
}
