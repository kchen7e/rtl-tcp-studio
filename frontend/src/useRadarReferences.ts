import { useEffect, useMemo, useState } from 'react'

import { fetchRadarReferences } from './api'
import { observerReference } from './radar-geometry'
import type { Landmark } from './radar-geometry'
import type {
  ObserverLocation,
  RadarReference,
  RadarReferenceModule,
} from './types'

const REFERENCE_COLOURS: Record<string, string> = {
  airport: '#94a3b8',
  harbour: '#7dd3fc',
  marina: '#7dd3fc',
  port: '#7dd3fc',
}
const DEFAULT_REFERENCE_COLOUR = '#64748b'
const NO_REFERENCES: Landmark[] = []

function toLandmark(reference: RadarReference): Landmark {
  return {
    name: reference.name,
    latitude: reference.latitude,
    longitude: reference.longitude,
    colour: REFERENCE_COLOURS[reference.kind] ?? DEFAULT_REFERENCE_COLOUR,
  }
}

interface ReferenceState {
  key: string
  references: Landmark[]
  error: string | null
}

export function useRadarReferences(
  module: RadarReferenceModule,
  observer: ObserverLocation,
  rangeKm: number,
) {
  const requestKey = `${module}:${observer.latitude.toFixed(6)}:${observer.longitude.toFixed(6)}:${rangeKm}`
  const [state, setState] = useState<ReferenceState>({
    key: '',
    references: NO_REFERENCES,
    error: null,
  })

  useEffect(() => {
    const controller = new AbortController()
    fetchRadarReferences(
      {
        module,
        latitude: observer.latitude,
        longitude: observer.longitude,
        range_km: rangeKm,
      },
      controller.signal,
    )
      .then((response) => {
        if (controller.signal.aborted) return
        setState({
          key: requestKey,
          references: response.references.map(toLandmark),
          error: null,
        })
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return
        setState({
          key: requestKey,
          references: NO_REFERENCES,
          error:
            error instanceof Error
              ? error.message
              : 'Reference labels are unavailable.',
        })
      })
    return () => controller.abort()
  }, [
    module,
    observer.latitude,
    observer.longitude,
    rangeKm,
    requestKey,
  ])

  const dynamicReferences =
    state.key === requestKey ? state.references : NO_REFERENCES
  const references = useMemo(
    () => [
      observerReference(observer),
      ...dynamicReferences,
    ],
    [observer, dynamicReferences],
  )
  return {
    references,
    error: state.key === requestKey ? state.error : null,
  }
}
