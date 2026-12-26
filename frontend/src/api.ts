import type {
  PlanesResponse,
  RadioConfig,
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

export function activateRadar(): Promise<ReceiverStatus> {
  return apiRequest<ReceiverStatus>('/api/radar/activate', {
    method: 'POST',
  })
}
