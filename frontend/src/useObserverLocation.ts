import { useCallback, useEffect, useRef, useState } from 'react'

import { DEFAULT_OBSERVER_LOCATION } from './radar-geometry'
import type { ObserverLocation } from './types'

const STORAGE_KEY = 'rtl-adsb.observer-location'

export interface ObserverLocationController {
  location: ObserverLocation
  following: boolean
  requesting: boolean
  error: string | null
  isSupported: boolean
  startFollowing: () => void
  stopFollowing: () => void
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
    return raw ? (parseStoredLocation(raw) ?? DEFAULT_OBSERVER_LOCATION) : DEFAULT_OBSERVER_LOCATION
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
  return 'Live location failed. Try again or enter coordinates manually.'
}

export function useObserverLocation(): ObserverLocationController {
  const [location, setLocation] = useState<ObserverLocation>(loadStoredLocation)
  const [following, setFollowing] = useState(false)
  const [requesting, setRequesting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const locationRef = useRef(location)
  const watchIdRef = useRef<number | null>(null)
  const watchGenerationRef = useRef(0)

  const applyLocation = useCallback((next: ObserverLocation) => {
    locationRef.current = next
    setLocation(next)
    persistLocation(next)
  }, [])

  const clearWatch = useCallback(() => {
    watchGenerationRef.current += 1
    if (watchIdRef.current != null) {
      if (typeof navigator !== 'undefined' && 'geolocation' in navigator) {
        navigator.geolocation.clearWatch(watchIdRef.current)
      }
      watchIdRef.current = null
    }
  }, [])

  useEffect(() => clearWatch, [clearWatch])

  const stopFollowing = useCallback(() => {
    clearWatch()
    setFollowing(false)
    setRequesting(false)
    setError(null)

    if (locationRef.current.source === 'live') {
      applyLocation({ ...locationRef.current, source: 'remembered' })
    }
  }, [applyLocation, clearWatch])

  const startFollowing = useCallback(() => {
    if (typeof navigator === 'undefined' || !('geolocation' in navigator)) {
      setError(
        'Live location is not supported by this browser. Enter coordinates manually.',
      )
      return
    }
    if (!window.isSecureContext) {
      setError(
        'Live location needs HTTPS or localhost. Enter coordinates manually, or serve the UI over HTTPS.',
      )
      return
    }

    clearWatch()
    const generation = watchGenerationRef.current
    setError(null)
    setRequesting(true)
    setFollowing(false)

    try {
      const watchId = navigator.geolocation.watchPosition(
        (position) => {
          if (watchGenerationRef.current !== generation) return

          const { latitude, longitude, accuracy } = position.coords
          if (!isValidCoordinates(latitude, longitude)) {
            clearWatch()
            setRequesting(false)
            setFollowing(false)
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
            source: 'live',
          })
          setRequesting(false)
          setFollowing(true)
          setError(null)
        },
        (geoError) => {
          if (watchGenerationRef.current !== generation) return

          clearWatch()
          setRequesting(false)
          setFollowing(false)
          if (locationRef.current.source === 'live') {
            applyLocation({ ...locationRef.current, source: 'remembered' })
          }
          setError(geolocationErrorMessage(geoError))
        },
        {
          enableHighAccuracy: true,
          maximumAge: 5_000,
          timeout: 20_000,
        },
      )

      if (watchGenerationRef.current !== generation) {
        navigator.geolocation.clearWatch(watchId)
      } else {
        watchIdRef.current = watchId
      }
    } catch {
      setRequesting(false)
      setFollowing(false)
      setError(
        'Live location could not be started. Enter coordinates manually.',
      )
    }
  }, [applyLocation, clearWatch])

  const setManualLocation = useCallback(
    (latitude: number, longitude: number): string | null => {
      if (!isValidCoordinates(latitude, longitude)) {
        return 'Latitude must be between -90 and 90, and longitude between -180 and 180.'
      }

      clearWatch()
      setFollowing(false)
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
    [applyLocation, clearWatch],
  )

  const resetLocation = useCallback(() => {
    clearWatch()
    setFollowing(false)
    setRequesting(false)
    setError(null)
    applyLocation(DEFAULT_OBSERVER_LOCATION)
  }, [applyLocation, clearWatch])

  return {
    location,
    following,
    requesting,
    error,
    isSupported:
      typeof navigator !== 'undefined' && 'geolocation' in navigator,
    startFollowing,
    stopFollowing,
    setManualLocation,
    resetLocation,
  }
}
