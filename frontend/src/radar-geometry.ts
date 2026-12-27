import type { ObserverLocation } from './types'

export const DEFAULT_OBSERVER_LOCATION: ObserverLocation = {
  latitude: -27.86,
  longitude: 153.31,
  accuracyMetres: null,
  source: 'default',
}

export interface GeoPoint {
  latitude: number
  longitude: number
}

export interface Landmark {
  name: string
  latitude: number
  longitude: number
  colour: string
}

const FLIGHT_REFERENCES: Landmark[] = [
  {
    name: 'Brisbane Airport (BNE)',
    latitude: -27.3842,
    longitude: 153.1175,
    colour: '#94a3b8',
  },
  {
    name: 'Gold Coast Airport (OOL)',
    latitude: -28.1644,
    longitude: 153.5047,
    colour: '#94a3b8',
  },
  {
    name: 'Surfers Paradise',
    latitude: -28.0027,
    longitude: 153.43,
    colour: '#64748b',
  },
  {
    name: 'Brisbane CBD',
    latitude: -27.4705,
    longitude: 153.026,
    colour: '#64748b',
  },
]

const MARITIME_REFERENCES: Landmark[] = [
  {
    name: 'Brisbane CBD',
    latitude: -27.4705,
    longitude: 153.026,
    colour: '#64748b',
  },
  {
    name: 'Surfers Paradise',
    latitude: -28.0027,
    longitude: 153.43,
    colour: '#64748b',
  },
]

function observerReference(observer: ObserverLocation): Landmark {
  return {
    name: 'You',
    latitude: observer.latitude,
    longitude: observer.longitude,
    colour: '#38bdf8',
  }
}

export function flightReferences(observer: ObserverLocation): Landmark[] {
  return [observerReference(observer), ...FLIGHT_REFERENCES]
}

export function maritimeReferences(observer: ObserverLocation): Landmark[] {
  return [observerReference(observer), ...MARITIME_REFERENCES]
}

export function toKilometres(
  latitude: number,
  longitude: number,
  origin: GeoPoint,
) {
  const deltaY = (latitude - origin.latitude) * 111.32
  const deltaX =
    (longitude - origin.longitude) *
    111.32 *
    Math.cos((origin.latitude * Math.PI) / 180)

  return {
    deltaX,
    deltaY,
    distance: Math.hypot(deltaX, deltaY),
  }
}
