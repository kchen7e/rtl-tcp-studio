import type { ContactKind, Vessel } from './types'

export function formatMmsi(mmsi: number): string {
  return String(mmsi).padStart(9, '0')
}

export function contactKindLabel(kind: ContactKind): string {
  return kind === 'aid_to_navigation' ? 'Aid to navigation' : 'Vessel'
}

export function vesselDisplayName(vessel: Vessel): string {
  if (vessel.name) return vessel.name
  return vessel.kind === 'aid_to_navigation'
    ? 'Unnamed aid to navigation'
    : 'Unnamed vessel'
}
