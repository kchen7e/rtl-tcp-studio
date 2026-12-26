import { useCallback, useEffect, useRef } from 'react'
import type { MouseEvent } from 'react'

import { formatFrequency } from '../radio-options'
import type { SpectrumFrame } from '../types'

const MAX_WATERFALL_ROWS = 160
const DB_MIN = -100
const DB_MAX = -15
const PLOT_LEFT = 42
const PLOT_RIGHT = 12
const WATERFALL_WIDTH = 1_024

interface SpectrumCanvasProps {
  frame: SpectrumFrame | null
  onFrequencySelect?: (frequencyHz: number) => void
}

function clamp(value: number, minimum: number, maximum: number): number {
  return Math.min(maximum, Math.max(minimum, value))
}

function buildWaterfallLookup(): Uint8ClampedArray {
  const stops: [number, [number, number, number]][] = [
    [0, [3, 7, 18]],
    [0.3, [8, 47, 73]],
    [0.58, [14, 116, 144]],
    [0.82, [56, 189, 248]],
    [1, [254, 240, 138]],
  ]
  const lookup = new Uint8ClampedArray(256 * 3)

  for (let index = 0; index < 256; index += 1) {
    const t = index / 255
    let lower = stops[0]
    let upper = stops[stops.length - 1]

    for (let stop = 0; stop < stops.length - 1; stop += 1) {
      if (t >= stops[stop][0] && t <= stops[stop + 1][0]) {
        lower = stops[stop]
        upper = stops[stop + 1]
        break
      }
    }

    const span = Math.max(0.0001, upper[0] - lower[0])
    const blend = clamp((t - lower[0]) / span, 0, 1)
    for (let channel = 0; channel < 3; channel += 1) {
      lookup[index * 3 + channel] = Math.round(
        lower[1][channel] + (upper[1][channel] - lower[1][channel]) * blend,
      )
    }
  }

  return lookup
}

const WATERFALL_LOOKUP = buildWaterfallLookup()

export function SpectrumCanvas({
  frame,
  onFrequencySelect,
}: SpectrumCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const waterfallRef = useRef<HTMLCanvasElement | null>(null)
  const historyRef = useRef<number[][]>([])
  const historyCenterRef = useRef<number | null>(null)
  const lastFrameRef = useRef<SpectrumFrame | null>(null)

  const draw = useCallback(() => {
    const canvas = canvasRef.current
    if (!canvas) return
    const bounds = canvas.getBoundingClientRect()
    if (bounds.width < 1 || bounds.height < 1) return

    const context = canvas.getContext('2d')
    if (!context) return

    const ratio = window.devicePixelRatio || 1
    const pixelWidth = Math.max(1, Math.round(bounds.width * ratio))
    const pixelHeight = Math.max(1, Math.round(bounds.height * ratio))
    if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
      canvas.width = pixelWidth
      canvas.height = pixelHeight
    }

    context.setTransform(ratio, 0, 0, ratio, 0, 0)
    context.fillStyle = '#070d19'
    context.fillRect(0, 0, bounds.width, bounds.height)

    const activeFrame = lastFrameRef.current
    if (!activeFrame) {
      context.fillStyle = '#64748b'
      context.font = '12px sans-serif'
      context.textAlign = 'center'
      context.fillText('Waiting for spectrum data…', bounds.width / 2, bounds.height / 2)
      return
    }

    const plotRight = bounds.width - PLOT_RIGHT
    const plotWidth = Math.max(1, plotRight - PLOT_LEFT)
    const plotTop = 16
    const plotBottom = Math.max(plotTop + 40, bounds.height * 0.4)
    const plotHeight = plotBottom - plotTop
    const waterfallTop = plotBottom + 24
    const waterfallBottom = bounds.height - 10
    const waterfallHeight = Math.max(1, waterfallBottom - waterfallTop)
    const bins = activeFrame.bins
    const binCount = bins.length

    const xForBin = (index: number) =>
      PLOT_LEFT + (index / Math.max(1, binCount - 1)) * plotWidth
    const yForDb = (db: number) =>
      plotBottom - clamp((db - DB_MIN) / (DB_MAX - DB_MIN), 0, 1) * plotHeight

    context.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace'
    context.lineWidth = 1
    context.textBaseline = 'middle'

    for (const db of [-20, -40, -60, -80]) {
      const y = yForDb(db)
      context.strokeStyle = '#142138'
      context.beginPath()
      context.moveTo(PLOT_LEFT, y)
      context.lineTo(plotRight, y)
      context.stroke()
      context.fillStyle = '#64748b'
      context.textAlign = 'right'
      context.fillText(`${db}`, PLOT_LEFT - 6, y)
    }

    const startHz = activeFrame.center_hz - activeFrame.sample_rate_hz / 2
    const centreHz = activeFrame.center_hz
    const endHz = activeFrame.center_hz + activeFrame.sample_rate_hz / 2
    const frequencyLabels: [number, number, CanvasTextAlign][] = [
      [startHz, PLOT_LEFT, 'left'],
      [centreHz, PLOT_LEFT + plotWidth / 2, 'center'],
      [endHz, plotRight, 'right'],
    ]

    for (const [frequency, x, alignment] of frequencyLabels) {
      context.strokeStyle = '#142138'
      context.beginPath()
      context.moveTo(x, plotTop)
      context.lineTo(x, plotBottom)
      context.stroke()
      context.fillStyle = '#64748b'
      context.textAlign = alignment
      context.fillText(formatFrequency(Math.max(0, frequency)), x, bounds.height - 1)
    }

    const gradient = context.createLinearGradient(0, plotTop, 0, plotBottom)
    gradient.addColorStop(0, 'rgba(56, 189, 248, 0.34)')
    gradient.addColorStop(1, 'rgba(56, 189, 248, 0.02)')

    context.beginPath()
    context.moveTo(PLOT_LEFT, plotBottom)
    for (let index = 0; index < binCount; index += 1) {
      context.lineTo(xForBin(index), yForDb(bins[index]))
    }
    context.lineTo(plotRight, plotBottom)
    context.closePath()
    context.fillStyle = gradient
    context.fill()

    context.beginPath()
    for (let index = 0; index < binCount; index += 1) {
      const x = xForBin(index)
      const y = yForDb(bins[index])
      if (index === 0) context.moveTo(x, y)
      else context.lineTo(x, y)
    }
    context.strokeStyle = '#38bdf8'
    context.lineWidth = 1.5
    context.stroke()

    context.fillStyle = '#64748b'
    context.textAlign = 'left'
    context.fillText('Waterfall', PLOT_LEFT, plotBottom + 12)

    const history = historyRef.current
    if (history.length > 0) {
      if (!waterfallRef.current) {
        waterfallRef.current = document.createElement('canvas')
        waterfallRef.current.width = WATERFALL_WIDTH
        waterfallRef.current.height = MAX_WATERFALL_ROWS
      }
      const waterfallCanvas = waterfallRef.current
      const waterfallContext = waterfallCanvas.getContext('2d')
      if (waterfallContext) {
        const image = waterfallContext.createImageData(
          WATERFALL_WIDTH,
          history.length,
        )
        const data = image.data

        for (let row = 0; row < history.length; row += 1) {
          const rowBins = history[row]
          for (let column = 0; column < WATERFALL_WIDTH; column += 1) {
            const bin = rowBins[Math.min(column, rowBins.length - 1)] ?? DB_MIN
            const index = Math.round(
              clamp((bin - DB_MIN) / (DB_MAX - DB_MIN), 0, 1) * 255,
            )
            const offset = (row * WATERFALL_WIDTH + column) * 4
            data[offset] = WATERFALL_LOOKUP[index * 3]
            data[offset + 1] = WATERFALL_LOOKUP[index * 3 + 1]
            data[offset + 2] = WATERFALL_LOOKUP[index * 3 + 2]
            data[offset + 3] = 255
          }
        }

        waterfallContext.putImageData(image, 0, 0)
        context.imageSmoothingEnabled = false
        context.drawImage(
          waterfallCanvas,
          0,
          0,
          WATERFALL_WIDTH,
          history.length,
          PLOT_LEFT,
          waterfallTop,
          plotWidth,
          waterfallHeight,
        )
      }
    } else {
      context.fillStyle = '#0f172a'
      context.fillRect(PLOT_LEFT, waterfallTop, plotWidth, waterfallHeight)
    }
  }, [])

  useEffect(() => {
    lastFrameRef.current = frame
    if (frame) {
      if (historyCenterRef.current !== frame.center_hz) {
        historyRef.current = []
        historyCenterRef.current = frame.center_hz
      }
      historyRef.current.unshift(frame.bins)
      if (historyRef.current.length > MAX_WATERFALL_ROWS) {
        historyRef.current.pop()
      }
    }
    draw()
  }, [frame, draw])

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return

    draw()
    const observer = new ResizeObserver(draw)
    observer.observe(canvas)
    return () => observer.disconnect()
  }, [draw])

  const selectFrequency = (event: MouseEvent<HTMLCanvasElement>) => {
    const frame = lastFrameRef.current
    if (!frame || !onFrequencySelect) return
    const bounds = event.currentTarget.getBoundingClientRect()
    const plotWidth = bounds.width - PLOT_LEFT - PLOT_RIGHT
    const fraction = clamp((event.clientX - bounds.left - PLOT_LEFT) / plotWidth, 0, 1)
    const frequencyHz = Math.round(
      frame.center_hz + (fraction - 0.5) * frame.sample_rate_hz,
    )
    onFrequencySelect(frequencyHz)
  }

  return (
    <canvas
      ref={canvasRef}
      className="block h-[min(62vh,620px)] min-h-[380px] w-full cursor-crosshair rounded-md"
      role="img"
      aria-label="Live RF spectrum and waterfall. Click to tune to a frequency."
      onClick={selectFrequency}
    />
  )
}
