import type {
  CatalogueRefreshReport,
  CatalogueResponse,
  Modulation,
  RadioConfig,
  RadioSettings,
  RadarReferenceModule,
  RadarReferencesResponse,
  ReceiverStatus,
  SpectrumConfig,
  SpectrumSettings,
} from './types'
import { getActiveClientToken } from './client-session'

const RECEIVER_REQUEST_TIMEOUT_MS = 15_000
const GEODATA_REQUEST_TIMEOUT_MS = 140_000

async function apiRequest<T>(path: string, init?: RequestInit): Promise<T> {
  const headers = new Headers(init?.headers)
  const token = getActiveClientToken()
  if (token) headers.set('X-Client-Token', token)

  const response = await fetch(path, {
    ...init,
    cache: 'no-store',
    headers,
  })

  if (!response.ok) {
    let message = `Receiver API returned HTTP ${response.status}`
    try {
      const payload = (await response.json()) as { error?: unknown }
      if (typeof payload.error === 'string') message = payload.error
    } catch {
      // The default HTTP error message is sufficient when no JSON body is present.
    }
    throw new Error(message)
  }

  return (await response.json()) as T
}

async function receiverRequest<T>(
  path: string,
  init?: RequestInit,
): Promise<T> {
  const controller = new AbortController()
  const timeout = window.setTimeout(
    () => controller.abort(),
    RECEIVER_REQUEST_TIMEOUT_MS,
  )
  try {
    return await apiRequest<T>(path, { ...init, signal: controller.signal })
  } catch (error) {
    if (controller.signal.aborted) {
      throw new Error('The receiver did not respond within 15 seconds.')
    }
    throw error
  } finally {
    window.clearTimeout(timeout)
  }
}

export function fetchReceiverStatus(): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/receiver/status')
}

export function fetchRadarReferences(
  request: {
    module: RadarReferenceModule
    latitude: number
    longitude: number
    range_km: number
  },
  signal?: AbortSignal,
): Promise<RadarReferencesResponse> {
  const controller = new AbortController()
  let timedOut = false
  const timeout = window.setTimeout(() => {
    timedOut = true
    controller.abort()
  }, GEODATA_REQUEST_TIMEOUT_MS)
  const abortFromCaller = () => controller.abort()
  if (signal?.aborted) controller.abort()
  else signal?.addEventListener('abort', abortFromCaller, { once: true })

  return apiRequest<RadarReferencesResponse>('/api/geodata/references', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(request),
    signal: controller.signal,
  })
    .catch((error) => {
      if (timedOut) throw new Error('Geodata request timed out.')
      throw error
    })
    .finally(() => {
      window.clearTimeout(timeout)
      signal?.removeEventListener('abort', abortFromCaller)
    })
}

export function tuneRadio(config: RadioConfig): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/radio/tune', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(config),
  })
}

export function tuneSpectrum(config: SpectrumConfig): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/spectrum/tune', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(config),
  })
}

export function setSpectrumSettings(
  settings: SpectrumSettings,
): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/spectrum/settings', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(settings),
  })
}

export function setRadioModulation(
  modulation: Modulation,
): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/radio/modulation', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ modulation }),
  })
}

export function setRadioSettings(
  settings: RadioSettings,
): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/radio/settings', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(settings),
  })
}

export function activateRadar(): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/radar/activate', {
    method: 'POST',
  })
}

export function activateMaritime(): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/maritime/activate', {
    method: 'POST',
  })
}

export function retryReceiver(): Promise<ReceiverStatus> {
  return receiverRequest<ReceiverStatus>('/api/receiver/retry', {
    method: 'POST',
  })
}

export interface CatalogueFilters {
  service?: string
  region?: string
  country?: string
  q?: string
  limit?: number
}

export function fetchCatalogue(
  filters: CatalogueFilters = {},
  signal?: AbortSignal,
): Promise<CatalogueResponse> {
  const parameters = new URLSearchParams()
  for (const [key, value] of Object.entries(filters)) {
    if (value !== undefined && value !== '') parameters.set(key, String(value))
  }
  const query = parameters.toString()
  return apiRequest<CatalogueResponse>(
    `/api/catalogue${query ? `?${query}` : ''}`,
    { signal },
  )
}

export function refreshCatalogue(): Promise<CatalogueRefreshReport> {
  return apiRequest<CatalogueRefreshReport>('/api/catalogue/refresh', {
    method: 'POST',
  })
}
