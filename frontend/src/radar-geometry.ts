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

export function observerReference(observer: ObserverLocation): Landmark {
  return {
    name: 'You',
    latitude: observer.latitude,
    longitude: observer.longitude,
    colour: '#38bdf8',
  }
}

export function toKilometres(
  latitude: number,
  longitude: number,
  origin: GeoPoint,
) {
  const earthRadiusKm = 6_371.0088
  const latitudeRadians = (value: number) => (value * Math.PI) / 180
  const unitSphere = (lat: number, lon: number) => {
    const phi = latitudeRadians(lat)
    const lambda = latitudeRadians(lon)
    const cosPhi = Math.cos(phi)
    return {
      x: cosPhi * Math.cos(lambda),
      y: cosPhi * Math.sin(lambda),
      z: Math.sin(phi),
    }
  }
  const point = unitSphere(latitude, longitude)
  const originPoint = unitSphere(origin.latitude, origin.longitude)
  const dx = point.x - originPoint.x
  const dy = point.y - originPoint.y
  const dz = point.z - originPoint.z
  const originPhi = latitudeRadians(origin.latitude)
  const originLambda = latitudeRadians(origin.longitude)
  const east =
    -Math.sin(originLambda) * dx + Math.cos(originLambda) * dy
  const north =
    -Math.sin(originPhi) * Math.cos(originLambda) * dx -
    Math.sin(originPhi) * Math.sin(originLambda) * dy +
    Math.cos(originPhi) * dz
  const deltaX = earthRadiusKm * east
  const deltaY = earthRadiusKm * north

  return {
    deltaX,
    deltaY,
    distance: Math.hypot(deltaX, deltaY),
  }
}
