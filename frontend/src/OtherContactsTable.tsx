import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import type { Plane, UnitSystem } from './types'

interface OtherContactsTableProps {
  planes: Plane[]
  unitSystem: UnitSystem
}

const HEAD_CLASS = 'h-auto px-1 py-1.5 text-[11px] font-semibold text-muted-foreground'
const CELL_CLASS = 'px-1 py-1.5 align-top tabular-nums'

export function OtherContactsTable({
  planes,
  unitSystem,
}: OtherContactsTableProps) {
  const metric = unitSystem === 'metric'

  return (
    <section
      aria-labelledby="other-contacts-heading"
      className="mt-4 shrink-0 border-t border-border pt-3"
    >
      <div className="flex items-baseline justify-between gap-2">
        <h2
          id="other-contacts-heading"
          className="text-sm leading-tight font-medium text-primary"
        >
          Other contacts
        </h2>
        <span className="text-[10px] tabular-nums text-muted-foreground">
          {planes.length}
        </span>
      </div>
      <p className="mt-0.5 mb-1.5 text-[10px] leading-snug text-muted-foreground">
        No radar position — Mode S replies or incomplete ADS-B.
      </p>

      <Table className="text-xs">
        <TableHeader>
          <TableRow className="border-border hover:bg-transparent">
            <TableHead className={HEAD_CLASS}>Flight</TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>
              Alt ({metric ? 'm' : 'ft'})
            </TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>
              Spd ({metric ? 'km/h' : 'kt'})
            </TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>Squawk</TableHead>
            <TableHead className={`${HEAD_CLASS} text-right`}>Seen (s)</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {planes.map((plane) => (
            <TableRow
              key={plane.icao}
              className={plane.stale ? 'opacity-60' : undefined}
            >
              <TableCell className={`${CELL_CLASS} whitespace-normal`}>
                <span className="block text-xs leading-tight font-bold">
                  {plane.callsign || plane.icao}
                </span>
                <span className="block text-[10px] leading-tight font-normal text-muted-foreground">
                  {plane.icao}
                </span>
              </TableCell>
              <TableCell className={`${CELL_CLASS} text-right`}>
                {plane.altitude != null
                  ? Math.round(
                      plane.altitude * (metric ? 0.3048 : 1),
                    ).toLocaleString('en-GB')
                  : '-'}
              </TableCell>
              <TableCell className={`${CELL_CLASS} text-right`}>
                {plane.groundspeed != null
                  ? metric
                    ? Math.round(plane.groundspeed * 1.852)
                    : plane.groundspeed
                  : '-'}
              </TableCell>
              <TableCell className={`${CELL_CLASS} text-right font-mono`}>
                {plane.squawk ?? '-'}
              </TableCell>
              <TableCell className={`${CELL_CLASS} text-right`}>
                {plane.age_sec}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </section>
  )
}
