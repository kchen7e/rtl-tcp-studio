import type { ContactKind } from './types'

export function formatMmsi(mmsi: number): string {
  return String(mmsi).padStart(9, '0')
}

export function contactKindLabel(kind: ContactKind): string {
  return kind === 'aid_to_navigation' ? 'Aid to navigation' : 'Vessel'
}
