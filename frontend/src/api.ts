import type {
  CatalogueRefreshReport,
  CatalogueResponse,
  Modulation,
  PlanesResponse,
  RadioConfig,
  RadioSettings,
  ReceiverStatus,
} from './types'

async function apiRequest<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    cache: 'no-store',
    ...init,
  })

  if (!response.ok) {
    let message = `Radar API returned HTTP ${response.status}`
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

export function fetchPlanes(signal?: AbortSignal): Promise<PlanesResponse> {
  return apiRequest<PlanesResponse>('/api/planes', { signal })
}

export function fetchReceiverStatus(): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/receiver/status')
}

export function tuneRadio(config: RadioConfig): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/radio/tune', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(config),
  })
}

export function setRadioModulation(
  modulation: Modulation,
): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/radio/modulation', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ modulation }),
  })
}

export function setRadioSettings(
  settings: RadioSettings,
): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/radio/settings', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(settings),
  })
}

export function activateRadar(): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/radar/activate', {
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
