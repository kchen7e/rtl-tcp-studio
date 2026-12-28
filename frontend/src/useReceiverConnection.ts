import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from 'react'

import { setActiveClientToken } from './client-session'
import type {
  ControlMessage,
  ControlView,
  PlanesResponse,
  ReceiverSnapshot,
  SpectrumFrame,
  VesselsResponse,
} from './types'

export type ReceiverConnectionStatus =
  | 'connecting'
  | 'active'
  | 'busy'
  | 'reconnecting'

const RETRY_DELAY_MS = 2_000

export interface ReceiverConnection {
  status: ReceiverConnectionStatus
  receiver: ReceiverSnapshot | null
  planes: PlanesResponse | null
  planesUpdatedAt: Date | null
  vessels: VesselsResponse | null
  vesselsUpdatedAt: Date | null
  spectrum: SpectrumFrame | null
  streamError: string | null
  subscribe: (view: ControlView) => void
  retry: () => void
}

export const ReceiverConnectionContext =
  createContext<ReceiverConnection | null>(null)

export function useReceiverConnection(): ReceiverConnection {
  const connection = useContext(ReceiverConnectionContext)
  if (!connection) {
    throw new Error(
      'useReceiverConnection must be used inside ReceiverConnectionContext',
    )
  }
  return connection
}

export function useReceiverConnectionController(): ReceiverConnection {
  const [status, setStatus] =
    useState<ReceiverConnectionStatus>('connecting')
  const [receiver, setReceiver] = useState<ReceiverSnapshot | null>(null)
  const [planes, setPlanes] = useState<PlanesResponse | null>(null)
  const [planesUpdatedAt, setPlanesUpdatedAt] = useState<Date | null>(null)
  const [vessels, setVessels] = useState<VesselsResponse | null>(null)
  const [vesselsUpdatedAt, setVesselsUpdatedAt] = useState<Date | null>(null)
  const [spectrum, setSpectrum] = useState<SpectrumFrame | null>(null)
  const [streamError, setStreamError] = useState<string | null>(null)
  const socketRef = useRef<WebSocket | null>(null)
  const retryTimerRef = useRef<number | null>(null)
  const mountedRef = useRef(false)
  const connectingRef = useRef(false)
  const viewRef = useRef<ControlView | null>(null)

  const clearRetry = useCallback(() => {
    if (retryTimerRef.current != null) {
      window.clearTimeout(retryTimerRef.current)
      retryTimerRef.current = null
    }
  }, [])

  const connect = useCallback(
    function connectSession() {
      if (!mountedRef.current || connectingRef.current) return
      clearRetry()
      connectingRef.current = true

      const scheme = window.location.protocol === 'https:' ? 'wss' : 'ws'
      const socket = new WebSocket(
        `${scheme}://${window.location.host}/api/control`,
      )
      socketRef.current = socket
      let claimed = false
      let busy = false

      const scheduleRetry = () => {
        if (!mountedRef.current || retryTimerRef.current != null) return
        retryTimerRef.current = window.setTimeout(() => {
          retryTimerRef.current = null
          connectSession()
        }, RETRY_DELAY_MS)
      }

      socket.onmessage = (event) => {
        if (socketRef.current !== socket) return

        let message: ControlMessage
        try {
          message = JSON.parse(event.data as string) as ControlMessage
        } catch {
          setStreamError('The receiver control stream sent an invalid update.')
          return
        }

        if (message.type === 'claimed') {
          claimed = true
          connectingRef.current = false
          setActiveClientToken(message.token)
          setReceiver(message.receiver)
          setPlanes(null)
          setPlanesUpdatedAt(null)
          setVessels(null)
          setVesselsUpdatedAt(null)
          setSpectrum(null)
          setStreamError(null)
          setStatus('active')
          return
        }

        if (message.type === 'busy') {
          busy = true
          connectingRef.current = false
          setActiveClientToken(null)
          setStatus('busy')
          scheduleRetry()
          if (socket.readyState < WebSocket.CLOSING) socket.close()
          return
        }

        setStreamError(null)
        if (message.type === 'receiver') {
          setReceiver(message.receiver)
        } else if (message.type === 'planes') {
          setPlanes(message.snapshot)
          setPlanesUpdatedAt(new Date())
        } else if (message.type === 'vessels') {
          setVessels(message.snapshot)
          setVesselsUpdatedAt(new Date())
        } else if (message.type === 'spectrum') {
          setSpectrum(message.frame)
        }
      }

      socket.onclose = () => {
        if (socketRef.current !== socket) return
        socketRef.current = null
        connectingRef.current = false
        if (!mountedRef.current) return

        setActiveClientToken(null)
        if (claimed) {
          setStatus('reconnecting')
        } else if (!busy) {
          setStatus('connecting')
        }
        scheduleRetry()
      }
    },
    [clearRetry],
  )

  useEffect(() => {
    mountedRef.current = true
    connect()

    return () => {
      mountedRef.current = false
      clearRetry()
      setActiveClientToken(null)
      const socket = socketRef.current
      socketRef.current = null
      connectingRef.current = false
      if (socket && socket.readyState < WebSocket.CLOSING) socket.close()
    }
  }, [clearRetry, connect])

  const subscribe = useCallback((view: ControlView) => {
    if (viewRef.current !== view) {
      viewRef.current = view
      setPlanes(null)
      setPlanesUpdatedAt(null)
      setVessels(null)
      setVesselsUpdatedAt(null)
      setSpectrum(null)
    }
    const socket = socketRef.current
    if (socket?.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ type: 'subscribe', view }))
    }
  }, [])

  const retry = useCallback(() => {
    if (!mountedRef.current) return
    clearRetry()
    const socket = socketRef.current
    socketRef.current = null
    connectingRef.current = false
    if (socket && socket.readyState < WebSocket.CLOSING) socket.close()
    setStatus('connecting')
    connect()
  }, [clearRetry, connect])

  return {
    status,
    receiver,
    planes,
    planesUpdatedAt,
    vessels,
    vesselsUpdatedAt,
    spectrum,
    streamError,
    subscribe,
    retry,
  }
}
