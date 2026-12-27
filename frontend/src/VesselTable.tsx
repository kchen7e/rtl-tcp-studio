import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { contactKindLabel, formatMmsi } from './vessel-format'
import type { Vessel } from './types'

const HEAD_CLASS =
  'h-auto px-1 py-1.5 text-[11px] font-semibold text-muted-foreground'
const CELL_CLASS = 'px-1 py-1.5 align-top tabular-nums'

function contactDisplayName(vessel: Vessel): string {
  if (vessel.name) return vessel.name
  return vessel.kind === 'aid_to_navigation'
    ? 'Unnamed aid to navigation'
    : 'Unnamed vessel'
}

interface VesselTableProps {
  vessels: Vessel[]
  hasLoaded: boolean
  selectedMmsi: number | null
  onSelect: (mmsi: number) => void
}

export function VesselTable({
  vessels,
  hasLoaded,
  selectedMmsi,
  onSelect,
}: VesselTableProps) {
  if (!hasLoaded && vessels.length === 0) {
    return (
      <div
        className="flex shrink-0 flex-col gap-2"
        aria-busy="true"
        aria-label="Loading AIS contacts"
      >
        {Array.from({ length: 5 }, (_, index) => (
          <Skeleton key={index} className="h-9 w-full" />
        ))}
      </div>
    )
  }

  if (vessels.length === 0) {
    return (
      <div className="flex min-h-40 shrink-0 flex-col items-center justify-center rounded-lg border border-dashed border-border px-4 py-8 text-center">
        <p className="text-sm font-medium">No AIS contacts detected yet</p>
        <p className="mt-1 max-w-md text-xs leading-relaxed text-muted-foreground">
          AIS is a VHF line-of-sight service. Reception improves near the coast
          and on the water, with antenna height, terrain and the transmitting
          vessel all affecting range.
        </p>
      </div>
    )
  }

  return (
    <div className="shrink-0 overflow-x-auto">
      <Table className="text-xs">
        <TableHeader>
          <TableRow className="border-border hover:bg-transparent">
            <TableHead className={HEAD_CLASS}>Contact</TableHead>
            <TableHead className={`${HEAD_CLASS} hidden md:table-cell`}>
              Status
            </TableHead>
            <TableHead className={`${HEAD_CLASS} hidden xl:table-cell`}>
              Type
            </TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>SOG (kn)</TableHead>
            <TableHead
              className={`${HEAD_CLASS} hidden text-right sm:table-cell`}
            >
              COG (°)
            </TableHead>
            <TableHead
              className={`${HEAD_CLASS} hidden text-right lg:table-cell`}
            >
              Hdg (°)
            </TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>
              Seen (s)
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {vessels.map((vessel) => {
            const isSelected = vessel.mmsi === selectedMmsi
            const name = contactDisplayName(vessel)
            const kind = contactKindLabel(vessel.kind)
            const rowClass = [
              'cursor-pointer',
              isSelected ? 'bg-primary/15 hover:bg-primary/15' : '',
              vessel.stale ? 'opacity-60' : '',
            ]
              .filter(Boolean)
              .join(' ')

            return (
              <TableRow
                key={vessel.mmsi}
                className={rowClass}
                title={
                  vessel.stale
                    ? 'No AIS report for more than five minutes'
                    : undefined
                }
                onClick={() => onSelect(vessel.mmsi)}
              >
                <TableCell className={`${CELL_CLASS} whitespace-normal`}>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="h-auto flex-col items-start gap-0.5 px-1 py-0.5 text-left font-normal whitespace-normal hover:bg-transparent"
                    aria-pressed={isSelected}
                    aria-label={`${isSelected ? 'Hide' : 'Show'} details for ${name}, MMSI ${formatMmsi(vessel.mmsi)}`}
                    onClick={(event) => {
                      event.stopPropagation()
                      onSelect(vessel.mmsi)
                    }}
                  >
                    <span className="text-xs leading-tight font-bold">
                      {name}
                    </span>
                    <span className="text-[10px] leading-tight font-normal text-muted-foreground">
                      MMSI {formatMmsi(vessel.mmsi)} · {kind}
                    </span>
                  </Button>
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden whitespace-normal md:table-cell`}
                >
                  {vessel.navigation_status ?? '—'}
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden whitespace-normal xl:table-cell`}
                >
                  {vessel.ship_type ?? kind}
                </TableCell>
                <TableCell className={`${CELL_CLASS} text-right`}>
                  {vessel.speed_over_ground_knots != null
                    ? vessel.speed_over_ground_knots.toFixed(1)
                    : '-'}
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden text-right sm:table-cell`}
                >
                  {vessel.course_over_ground_degrees != null
                    ? `${Math.round(vessel.course_over_ground_degrees)}°`
                    : '-'}
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden text-right lg:table-cell`}
                >
                  {vessel.heading_degrees != null
                    ? `${vessel.heading_degrees}°`
                    : '-'}
                </TableCell>
                <TableCell className={`${CELL_CLASS} text-right`}>
                  {vessel.age_sec}
                </TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
    </div>
  )
}

function Detail({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-[10px] leading-snug text-muted-foreground">{label}</dt>
      <dd className="truncate font-medium text-slate-100" title={value}>
        {value}
      </dd>
    </div>
  )
}

function formatTime(timestamp: number): string {
  return new Date(timestamp * 1000).toLocaleTimeString('en-GB', {
    hour12: false,
  })
}

export function VesselDetails({ vessel }: { vessel: Vessel }) {
  const kind = contactKindLabel(vessel.kind)
  const position =
    vessel.latitude != null && vessel.longitude != null
      ? `${vessel.latitude.toFixed(4)}°, ${vessel.longitude.toFixed(4)}°`
      : 'Not reported'
  const dimensions =
    vessel.length_metres != null || vessel.beam_metres != null
      ? `${vessel.length_metres != null ? `${vessel.length_metres} m` : '—'} × ${
          vessel.beam_metres != null ? `${vessel.beam_metres} m` : '—'
        }`
      : 'Not reported'
  const courseAndHeading =
    vessel.course_over_ground_degrees != null ||
    vessel.heading_degrees != null
      ? `${
          vessel.course_over_ground_degrees != null
            ? `${Math.round(vessel.course_over_ground_degrees)}°`
            : '—'
        } / ${vessel.heading_degrees != null ? `${vessel.heading_degrees}°` : '—'}`
      : 'Not reported'
  const speed =
    vessel.speed_over_ground_knots != null
      ? `${vessel.speed_over_ground_knots.toFixed(1)} kn`
      : 'Not reported'

  return (
    <section
      aria-label={`${contactDisplayName(vessel)} details`}
      className="mb-3 shrink-0 rounded-lg border border-border bg-[#111c33] p-3"
    >
      <div className="mb-2 flex flex-wrap items-baseline justify-between gap-2">
        <h3 className="text-sm font-medium text-primary">
          {contactDisplayName(vessel)}
        </h3>
        <span className="text-[10px] text-muted-foreground">
          MMSI {formatMmsi(vessel.mmsi)} · {kind}
        </span>
      </div>
      <dl className="grid grid-cols-2 gap-x-4 gap-y-2 text-[11px] sm:grid-cols-3 lg:grid-cols-4">
        <Detail label="Type" value={vessel.ship_type ?? kind} />
        <Detail
          label="Navigation status"
          value={vessel.navigation_status ?? 'Not reported'}
        />
        <Detail label="Call sign" value={vessel.callsign ?? '—'} />
        <Detail
          label="IMO number"
          value={vessel.imo_number != null ? String(vessel.imo_number) : '—'}
        />
        <Detail label="Destination" value={vessel.destination ?? '—'} />
        <Detail label="Position" value={position} />
        <Detail label="Speed over ground" value={speed} />
        <Detail label="Course / heading" value={courseAndHeading} />
        <Detail label="Length × beam" value={dimensions} />
        <Detail label="Messages" value={String(vessel.msgs)} />
        <Detail label="First seen" value={formatTime(vessel.first_seen)} />
        <Detail label="Last report" value={`${vessel.age_sec} s ago`} />
      </dl>
    </section>
  )
}
