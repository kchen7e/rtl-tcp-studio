import { useEffect, useState } from 'react'
import { CircleAlert, Ship } from 'lucide-react'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Card, CardContent } from '@/components/ui/card'
import { VesselDetails, VesselTable } from '../VesselTable'
import type { VesselsResponse } from '../types'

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

export function MaritimeModule({ sdrEnabled }: { sdrEnabled: boolean }) {
  const [snapshot, setSnapshot] = useState<VesselsResponse | null>(null)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const [lastUpdated, setLastUpdated] = useState<Date | null>(null)
  const [selectedMmsi, setSelectedMmsi] = useState<number | null>(null)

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

      {selectedVessel && <VesselDetails vessel={selectedVessel} />}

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
