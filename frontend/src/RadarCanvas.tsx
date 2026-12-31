import { useEffect, useRef } from 'react'
import {
  type GeoPoint,
  type Landmark,
  toKilometres,
} from './radar-geometry'
import { RADAR_BACKGROUND } from './radar-style'

export type RadarPoint = GeoPoint

export interface RadarView {
  x: number
  y: number
  selected: boolean
  project: (latitude: number, longitude: number) => { x: number; y: number }
}

/**
 * A domain-supplied radar layer: its data plus the geometry and drawing
 * callbacks needed by the shared canvas. The canvas owns the mechanics
 * (sizing, projection, range rings, references and culling); the plot owns
 * what each target looks like.
 */
export interface RadarPlot<T> {
  targets: T[]
  selectedId: string | null
  id: (target: T) => string
  position: (target: T) => RadarPoint | null
  draw: (
    context: CanvasRenderingContext2D,
    target: T,
    view: RadarView,
  ) => void
}

interface RadarCanvasProps<T> {
  plot: RadarPlot<T>
  rangeKm: number
  origin: GeoPoint
  references: Landmark[]
  ariaLabel: string
}

export function RadarCanvas<T>({
  plot,
  rangeKm,
  origin,
  references,
  ariaLabel,
}: RadarCanvasProps<T>) {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return

    const draw = () => {
      const bounds = canvas.getBoundingClientRect()
      if (bounds.width < 1 || bounds.height < 1) return

      const context = canvas.getContext('2d')
      if (!context) return

      const devicePixelRatio = window.devicePixelRatio || 1
      const pixelWidth = Math.max(1, Math.round(bounds.width * devicePixelRatio))
      const pixelHeight = Math.max(1, Math.round(bounds.height * devicePixelRatio))

      if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
        canvas.width = pixelWidth
        canvas.height = pixelHeight
      }

      context.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0)
      context.fillStyle = RADAR_BACKGROUND
      context.fillRect(0, 0, bounds.width, bounds.height)

      const centreX = bounds.width / 2
      const centreY = bounds.height / 2
      const maximumRangeKm = Math.max(1, rangeKm)
      const pixelsPerKm = Math.max(
        1,
        (Math.min(centreX, centreY) - 30) / maximumRangeKm,
      )
      const project = (latitude: number, longitude: number) => {
        const { deltaX, deltaY } = toKilometres(latitude, longitude, origin)
        return {
          x: centreX + deltaX * pixelsPerKm,
          y: centreY - deltaY * pixelsPerKm,
        }
      }

      context.strokeStyle = '#16243d'
      context.fillStyle = '#475569'
      context.font = '11px sans-serif'
      context.lineWidth = 1

      for (let step = 1; step <= 4; step += 1) {
        const ringKm = (maximumRangeKm / 4) * step
        const ringRadius = ringKm * pixelsPerKm

        context.beginPath()
        context.arc(centreX, centreY, ringRadius, 0, Math.PI * 2)
        context.stroke()
        context.fillText(
          `${ringKm.toFixed(0)} km`,
          centreX + 4,
          centreY - ringRadius + 12,
        )
      }

      context.beginPath()
      context.moveTo(centreX, 15)
      context.lineTo(centreX, bounds.height - 15)
      context.moveTo(15, centreY)
      context.lineTo(bounds.width - 15, centreY)
      context.stroke()

      for (const reference of references) {
        const referencePoint = project(
          reference.latitude,
          reference.longitude,
        )

        context.fillStyle = reference.colour
        context.beginPath()
        context.arc(referencePoint.x, referencePoint.y, 3.5, 0, Math.PI * 2)
        context.fill()
      }

      const occupied: Array<{
        left: number
        top: number
        right: number
        bottom: number
      }> = []
      const labelCandidates = [
        { dx: 7, dy: 0, align: 'left' as const },
        { dx: -7, dy: 0, align: 'right' as const },
        { dx: 0, dy: -11, align: 'center' as const },
        { dx: 0, dy: 11, align: 'center' as const },
        { dx: 7, dy: -11, align: 'left' as const },
        { dx: -7, dy: -11, align: 'right' as const },
        { dx: 7, dy: 11, align: 'left' as const },
        { dx: -7, dy: 11, align: 'right' as const },
      ]
      const labelHeight = 13
      context.textBaseline = 'middle'
      for (const reference of references) {
        const referencePoint = project(
          reference.latitude,
          reference.longitude,
        )
        const textWidth = context.measureText(reference.name).width
        for (const candidate of labelCandidates) {
          const drawX = referencePoint.x + candidate.dx
          const drawY = referencePoint.y + candidate.dy
          const left =
            candidate.align === 'left'
              ? drawX
              : candidate.align === 'right'
                ? drawX - textWidth
                : drawX - textWidth / 2
          const box = {
            left: left - 2,
            top: drawY - labelHeight / 2 - 1,
            right: left + textWidth + 2,
            bottom: drawY + labelHeight / 2 + 1,
          }
          if (
            box.left < 0 ||
            box.right > bounds.width ||
            box.top < 0 ||
            box.bottom > bounds.height ||
            occupied.some(
              (other) =>
                box.left < other.right &&
                box.right > other.left &&
                box.top < other.bottom &&
                box.bottom > other.top,
            )
          ) {
            continue
          }
          occupied.push(box)
          context.fillStyle = reference.colour
          context.textAlign = candidate.align
          context.fillText(reference.name, drawX, drawY)
          break
        }
      }
      context.textAlign = 'left'
      context.textBaseline = 'alphabetic'

      for (const target of plot.targets) {
        const position = plot.position(target)
        if (!position) continue

        const { x, y } = project(position.latitude, position.longitude)
        if (x < -20 || x > bounds.width + 20 || y < -20 || y > bounds.height + 20) {
          continue
        }

        plot.draw(context, target, {
          x,
          y,
          selected: plot.id(target) === plot.selectedId,
          project,
        })
      }
    }

    draw()

    const resizeObserver = new ResizeObserver(draw)
    resizeObserver.observe(canvas)
    window.addEventListener('resize', draw)

    return () => {
      resizeObserver.disconnect()
      window.removeEventListener('resize', draw)
    }
  }, [plot, rangeKm, origin, references])

  return (
    <canvas
      ref={canvasRef}
      className="block h-full w-full"
      role="img"
      aria-label={ariaLabel}
    />
  )
}
