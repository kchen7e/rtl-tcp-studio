import { useEffect, useState } from 'react'

import type { ReceiverIssue, ReceiverSnapshot } from './types'

function streamIssue(message: string, severity: 'warning' | 'error'): ReceiverIssue {
  return {
    severity,
    source: 'radio-events',
    message,
    timestamp: Date.now() / 1000,
  }
}

export function useReceiverEvents() {
  const [snapshot, setSnapshot] = useState<ReceiverSnapshot | null>(null)
  const [connectionIssue, setConnectionIssue] = useState<ReceiverIssue | null>(
    null,
  )

  useEffect(() => {
    const source = new EventSource('/api/radio/events')
    source.onopen = () => {
      setConnectionIssue(null)
    }
    source.onmessage = (event) => {
      try {
        const next = JSON.parse(event.data) as ReceiverSnapshot
        setSnapshot(next)
        setConnectionIssue(null)
      } catch {
        setConnectionIssue(
          streamIssue(
            'The receiver event stream sent an invalid update.',
            'error',
          ),
        )
      }
    }
    source.onerror = () => {
      setConnectionIssue(
        streamIssue(
          'Connection to receiver events was lost. Retrying…',
          'warning',
        ),
      )
    }

    return () => {
      source.close()
    }
  }, [])

  return {
    snapshot,
    issue: snapshot?.issue ?? connectionIssue,
  }
}
