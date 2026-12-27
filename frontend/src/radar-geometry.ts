export const HOME = {
  latitude: -27.86,
  longitude: 153.31,
} as const

export interface Landmark {
  name: string
  latitude: number
  longitude: number
  colour: string
}

export const LANDMARKS: Landmark[] = [
  {
    name: 'Coomera (You)',
    latitude: HOME.latitude,
    longitude: HOME.longitude,
    colour: '#38bdf8',
  },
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

export const MARITIME_REFERENCES: Landmark[] = [
  {
    name: 'Coomera (You)',
    latitude: HOME.latitude,
    longitude: HOME.longitude,
    colour: '#38bdf8',
  },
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

export function toKilometres(latitude: number, longitude: number) {
  const deltaY = (latitude - HOME.latitude) * 111.32
  const deltaX =
    (longitude - HOME.longitude) * 111.32 * Math.cos((HOME.latitude * Math.PI) / 180)

  return {
    deltaX,
    deltaY,
    distance: Math.hypot(deltaX, deltaY),
  }
}
