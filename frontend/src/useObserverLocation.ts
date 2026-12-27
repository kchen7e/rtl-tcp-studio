import { useCallback, useEffect, useRef, useState } from 'react'

import { DEFAULT_OBSERVER_LOCATION } from './radar-geometry'
import type { ObserverLocation } from './types'

const STORAGE_KEY = 'rtl-adsb.observer-location'

export interface ObserverLocationController {
  location: ObserverLocation
  requesting: boolean
  error: string | null
  isSupported: boolean
  readCurrentLocation: () => void
  setManualLocation: (latitude: number, longitude: number) => string | null
  resetLocation: () => void
}

function isValidCoordinates(latitude: number, longitude: number): boolean {
  return (
    Number.isFinite(latitude) &&
    Number.isFinite(longitude) &&
    latitude >= -90 &&
    latitude <= 90 &&
    longitude >= -180 &&
    longitude <= 180
  )
}

function parseStoredLocation(raw: string): ObserverLocation | null {
  try {
    const parsed: unknown = JSON.parse(raw)
    if (typeof parsed !== 'object' || parsed === null) return null

    const value = parsed as Record<string, unknown>
    if (
      typeof value.latitude !== 'number' ||
      typeof value.longitude !== 'number' ||
      !isValidCoordinates(value.latitude, value.longitude)
    ) {
      return null
    }

    return {
      latitude: value.latitude,
      longitude: value.longitude,
      accuracyMetres:
        typeof value.accuracyMetres === 'number' &&
        Number.isFinite(value.accuracyMetres) &&
        value.accuracyMetres >= 0
          ? value.accuracyMetres
          : null,
      source: value.source === 'manual' ? 'manual' : 'remembered',
    }
  } catch {
    return null
  }
}

function loadStoredLocation(): ObserverLocation {
  if (typeof window === 'undefined') return DEFAULT_OBSERVER_LOCATION

  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return DEFAULT_OBSERVER_LOCATION
    return parseStoredLocation(raw) ?? DEFAULT_OBSERVER_LOCATION
  } catch {
    return DEFAULT_OBSERVER_LOCATION
  }
}

function persistLocation(location: ObserverLocation) {
  try {
    if (location.source === 'default') {
      window.localStorage.removeItem(STORAGE_KEY)
      return
    }

    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        latitude: location.latitude,
        longitude: location.longitude,
        accuracyMetres: location.accuracyMetres,
        source: location.source === 'manual' ? 'manual' : 'remembered',
      }),
    )
  } catch {
    // Location still works for this page view without storage access.
  }
}

function geolocationErrorMessage(error: GeolocationPositionError): string {
  if (error.code === 1) {
    return 'Location permission was denied. Allow location access for this site, or enter coordinates manually.'
  }
  if (error.code === 2) {
    return 'The device could not determine its location. Move to a clearer view of the sky, or enter coordinates manually.'
  }
  if (error.code === 3) {
    return 'The location request timed out. Try again or enter coordinates manually.'
  }
  return 'The current location could not be read. Enter coordinates manually.'
}

export function useObserverLocation(): ObserverLocationController {
  const [location, setLocation] = useState<ObserverLocation>(loadStoredLocation)
  const [requesting, setRequesting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const requestGenerationRef = useRef(0)

  const applyLocation = useCallback((next: ObserverLocation) => {
    setLocation(next)
    persistLocation(next)
  }, [])

  useEffect(
    () => () => {
      requestGenerationRef.current += 1
    },
    [],
  )

  const readCurrentLocation = useCallback(() => {
    if (typeof navigator === 'undefined' || !('geolocation' in navigator)) {
      setError(
        'Current location is not supported by this browser. Enter coordinates manually.',
      )
      return
    }
    if (!window.isSecureContext) {
      setError(
        'Reading the current location needs HTTPS or localhost. Enter coordinates manually, or serve the UI over HTTPS.',
      )
      return
    }

    const generation = ++requestGenerationRef.current
    setError(null)
    setRequesting(true)

    try {
      navigator.geolocation.getCurrentPosition(
        (position) => {
          if (requestGenerationRef.current !== generation) return

          const { latitude, longitude, accuracy } = position.coords
          if (!isValidCoordinates(latitude, longitude)) {
            setRequesting(false)
            setError(
              'The device returned an invalid location. Try again or enter coordinates manually.',
            )
            return
          }

          applyLocation({
            latitude,
            longitude,
            accuracyMetres:
              Number.isFinite(accuracy) && accuracy >= 0 ? accuracy : null,
            source: 'current',
          })
          setRequesting(false)
          setError(null)
        },
        (geoError) => {
          if (requestGenerationRef.current !== generation) return

          setRequesting(false)
          setError(geolocationErrorMessage(geoError))
        },
        {
          enableHighAccuracy: true,
          maximumAge: 0,
          timeout: 20_000,
        },
      )
    } catch {
      if (requestGenerationRef.current !== generation) return
      setRequesting(false)
      setError(
        'The current location could not be read. Enter coordinates manually.',
      )
    }
  }, [applyLocation])

  const setManualLocation = useCallback(
    (latitude: number, longitude: number): string | null => {
      if (!isValidCoordinates(latitude, longitude)) {
        return 'Latitude must be between -90 and 90, and longitude between -180 and 180.'
      }

      requestGenerationRef.current += 1
      setRequesting(false)
      setError(null)
      applyLocation({
        latitude,
        longitude,
        accuracyMetres: null,
        source: 'manual',
      })
      return null
    },
    [applyLocation],
  )

  const resetLocation = useCallback(() => {
    requestGenerationRef.current += 1
    setRequesting(false)
    setError(null)
    applyLocation(DEFAULT_OBSERVER_LOCATION)
  }, [applyLocation])

  return {
    location,
    requesting,
    error,
    isSupported:
      typeof navigator !== 'undefined' && 'geolocation' in navigator,
    readCurrentLocation,
    setManualLocation,
    resetLocation,
  }
}
