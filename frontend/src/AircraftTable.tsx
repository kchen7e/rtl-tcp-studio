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
import { type GeoPoint, toKilometres } from './radar-geometry'
import type { Plane, UnitSystem } from './types'

interface AircraftTableProps {
  planes: Plane[]
  selectedIcao: string | null
  hasLoaded: boolean
  unitSystem: UnitSystem
  origin: GeoPoint
  emptyTitle?: string
  emptyDescription?: string
  onSelect: (icao: string) => void
}

const HEAD_CLASS = 'h-auto px-1 py-1.5 text-[11px] font-semibold text-muted-foreground'
const CELL_CLASS = 'px-1 py-1.5 align-top tabular-nums'

export function AircraftTable({
  planes,
  selectedIcao,
  hasLoaded,
  unitSystem,
  origin,
  emptyTitle = 'No aircraft detected yet',
  emptyDescription = 'New messages will appear here automatically.',
  onSelect,
}: AircraftTableProps) {
  const metric = unitSystem === 'metric'
  if (!hasLoaded && planes.length === 0) {
    return (
      <div
        className="flex shrink-0 flex-col gap-2"
        aria-busy="true"
        aria-label="Loading aircraft"
      >
        {Array.from({ length: 5 }, (_, index) => (
          <Skeleton key={index} className="h-9 w-full" />
        ))}
      </div>
    )
  }

  if (planes.length === 0) {
    return (
      <div className="flex min-h-32 shrink-0 flex-col items-center justify-center rounded-lg border border-dashed border-border px-4 py-8 text-center">
        <p className="text-sm font-medium">{emptyTitle}</p>
        <p className="mt-1 text-xs text-muted-foreground">
          {emptyDescription}
        </p>
      </div>
    )
  }

  return (
    <div className="shrink-0">
      <Table className="text-xs">
        <TableHeader>
          <TableRow className="border-border hover:bg-transparent">
            <TableHead className={HEAD_CLASS}>Flight</TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>
              Alt ({metric ? 'm' : 'ft'})
            </TableHead>
            <TableHead className={`${HEAD_CLASS} hidden text-right sm:table-cell`}>
              Spd ({metric ? 'km/h' : 'kt'})
            </TableHead>
            <TableHead className={`${HEAD_CLASS} hidden text-right sm:table-cell`}>
              Hdg
            </TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>Dist (km)</TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>Seen (s)</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {planes.map((plane) => {
            const isSelected = plane.icao === selectedIcao
            const distanceText =
              plane.latitude != null && plane.longitude != null
                ? toKilometres(
                    plane.latitude,
                    plane.longitude,
                    origin,
                  ).distance.toFixed(1)
                : '-'

            return (
              <TableRow
                key={plane.icao}
                className={
                  `${isSelected ? 'cursor-pointer bg-primary/15 hover:bg-primary/15' : 'cursor-pointer'}${plane.stale ? ' opacity-60' : ''}`
                }
                onClick={() => onSelect(plane.icao)}
              >
                <TableCell className={`${CELL_CLASS} whitespace-normal`}>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="h-auto flex-col items-start gap-0.5 px-1 py-0.5 text-left font-normal whitespace-normal hover:bg-transparent"
                    aria-pressed={isSelected}
                    aria-label={`${isSelected ? 'Stop highlighting' : 'Highlight'} ${plane.callsign || plane.icao} on the radar`}
                    onClick={(event) => {
                      event.stopPropagation()
                      onSelect(plane.icao)
                    }}
                  >
                    <span className="text-xs leading-tight font-bold">
                      {plane.callsign || plane.icao}
                    </span>
                    <span className="text-[10px] leading-tight font-normal text-muted-foreground">
                      {plane.icao}
                      {plane.squawk ? ` · Squawk ${plane.squawk}` : ''}
                    </span>
                  </Button>
                </TableCell>
                <TableCell className={`${CELL_CLASS} text-right`}>
                  {plane.altitude != null
                    ? Math.round(
                        plane.altitude * (metric ? 0.3048 : 1),
                      ).toLocaleString('en-GB')
                    : '-'}
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden text-right sm:table-cell`}
                >
                  {plane.groundspeed != null
                    ? metric
                      ? Math.round(plane.groundspeed * 1.852)
                      : plane.groundspeed
                    : '-'}
                </TableCell>
                <TableCell
                  className={`${CELL_CLASS} hidden text-right sm:table-cell`}
                >
                  {plane.track != null ? `${plane.track}°` : '-'}
                </TableCell>
                <TableCell className={`${CELL_CLASS} text-right`}>
                  {distanceText}
                </TableCell>
                <TableCell className={`${CELL_CLASS} text-right`}>
                  {plane.age_sec}
                </TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
    </div>
  )
}
