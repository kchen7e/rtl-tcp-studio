import { useEffect, useRef, useState } from 'react'

import { clientStreamUrl } from '../client-session'

export function useRadioAudio() {
  const [playing, setPlaying] = useState(false)
  const [volume, setVolume] = useState(0.15)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const contextRef = useRef<AudioContext | null>(null)
  const gainRef = useRef<GainNode | null>(null)
  const nextPlayTimeRef = useRef(0)
  const sourcesRef = useRef<Set<AudioBufferSourceNode>>(new Set())

  useEffect(() => {
    if (!playing) return

    const context = contextRef.current
    const gain = gainRef.current
    if (!context || !gain) {
      setErrorMessage('Audio playback could not be initialised.')
      setPlaying(false)
      return
    }

    let cancelled = false
    const activeSources = sourcesRef.current
    const scheme = window.location.protocol === 'https:' ? 'wss' : 'ws'
    const socket = new WebSocket(
      clientStreamUrl(
        `${scheme}://${window.location.host}/api/radio/audio`,
      ),
    )
    socket.binaryType = 'arraybuffer'
    nextPlayTimeRef.current = context.currentTime + 0.08

    socket.onopen = () => setErrorMessage(null)
    socket.onmessage = (event) => {
      if (!(event.data instanceof ArrayBuffer)) return
      const view = new DataView(event.data)
      const sampleCount = event.data.byteLength / 2
      const channel = new Float32Array(sampleCount)

      for (let index = 0; index < sampleCount; index += 1) {
        channel[index] = view.getInt16(index * 2, true) / 32768
      }

      const buffer = context.createBuffer(1, sampleCount, 48000)
      buffer.copyToChannel(channel, 0)

      const source = context.createBufferSource()
      source.buffer = buffer
      source.connect(gain)
      sourcesRef.current.add(source)
      source.onended = () => sourcesRef.current.delete(source)

      const now = context.currentTime
      if (nextPlayTimeRef.current < now + 0.02) {
        nextPlayTimeRef.current = now + 0.05
      }
      if (nextPlayTimeRef.current > now + 0.8) {
        nextPlayTimeRef.current = now + 0.05
      }
      source.start(nextPlayTimeRef.current)
      nextPlayTimeRef.current += buffer.duration
    }
    socket.onerror = () => {
      if (!cancelled) setErrorMessage('Could not connect to the audio stream.')
    }
    socket.onclose = () => {
      if (!cancelled) {
        setErrorMessage('The audio stream disconnected. Select Play audio to retry.')
        setPlaying(false)
      }
    }

    return () => {
      cancelled = true
      socket.close()
      for (const source of activeSources) {
        try {
          source.stop()
        } catch {
          // A source that has already finished needs no further cleanup.
        }
      }
      activeSources.clear()
      nextPlayTimeRef.current = 0
    }
  }, [playing])

  useEffect(() => {
    if (gainRef.current) {
      gainRef.current.gain.value = volume
    }
  }, [volume])

  const togglePlaying = async () => {
    if (playing) {
      setPlaying(false)
      return
    }

    try {
      let context = contextRef.current
      if (!context) {
        context = new AudioContext({ sampleRate: 48000 })
        contextRef.current = context

        const gain = context.createGain()
        gain.gain.value = volume
        gain.connect(context.destination)
        gainRef.current = gain
      }

      await context.resume()
      setErrorMessage(null)
      setPlaying(true)
    } catch {
      setErrorMessage('Audio playback could not start in this browser.')
    }
  }

  return {
    playing,
    volume,
    setVolume,
    togglePlaying,
    errorMessage,
  }
}
