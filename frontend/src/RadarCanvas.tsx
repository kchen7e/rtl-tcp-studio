import { useEffect, useRef } from 'react'
import { LANDMARKS, toKilometres } from './radar-geometry'
import type { Plane, UnitSystem } from './types'

interface RadarCanvasProps {
  planes: Plane[]
  rangeKm: number
  selectedIcao: string | null
  unitSystem: UnitSystem
}

export function RadarCanvas({
  planes,
  rangeKm,
  selectedIcao,
  unitSystem,
}: RadarCanvasProps) {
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
      context.fillStyle = '#070d19'
      context.fillRect(0, 0, bounds.width, bounds.height)

      const centreX = bounds.width / 2
      const centreY = bounds.height / 2
      const maximumRangeKm = Math.max(1, rangeKm)
      const pixelsPerKm = Math.max(
        1,
        (Math.min(centreX, centreY) - 30) / maximumRangeKm,
      )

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

      for (const landmark of LANDMARKS) {
        const { deltaX, deltaY } = toKilometres(
          landmark.latitude,
          landmark.longitude,
        )
        const landmarkX = centreX + deltaX * pixelsPerKm
        const landmarkY = centreY - deltaY * pixelsPerKm

        context.fillStyle = landmark.colour
        context.beginPath()
        context.arc(landmarkX, landmarkY, 3.5, 0, Math.PI * 2)
        context.fill()
        context.fillText(
          landmark.name,
          landmarkX + 6,
          landmarkY + 4,
        )
      }

      for (const plane of planes) {
        if (plane.latitude == null || plane.longitude == null) continue

        const isSelected = plane.icao === selectedIcao

        if (plane.trail.length > 1) {
          context.setLineDash(plane.stale ? [4, 4] : [])
          context.strokeStyle = isSelected
            ? plane.stale
              ? '#a16207'
              : '#facc15'
            : plane.stale
              ? 'rgba(100, 116, 139, 0.65)'
              : 'rgba(56, 189, 248, 0.55)'
          context.lineWidth = isSelected ? 2.5 : 1.5
          context.beginPath()

          plane.trail.forEach((point, index) => {
            const { deltaX, deltaY } = toKilometres(point[0], point[1])
            const trailX = centreX + deltaX * pixelsPerKm
            const trailY = centreY - deltaY * pixelsPerKm

            if (index === 0) {
              context.moveTo(trailX, trailY)
            } else {
              context.lineTo(trailX, trailY)
            }
          })
          context.stroke()
          context.setLineDash([])
        }

        const { deltaX, deltaY } = toKilometres(plane.latitude, plane.longitude)
        const planeX = centreX + deltaX * pixelsPerKm
        const planeY = centreY - deltaY * pixelsPerKm

        context.save()
        context.translate(planeX, planeY)
        context.rotate(((plane.track ?? 0) * Math.PI) / 180)
        context.fillStyle = isSelected
          ? plane.stale
            ? '#a16207'
            : '#facc15'
          : plane.stale
            ? '#64748b'
            : '#38bdf8'
        context.beginPath()
        context.moveTo(0, -9)
        context.lineTo(6, 7)
        context.lineTo(0, 4)
        context.lineTo(-6, 7)
        context.closePath()
        context.fill()
        context.restore()

        context.fillStyle = isSelected
          ? plane.stale
            ? '#ca8a04'
            : '#fef08a'
          : plane.stale
            ? '#64748b'
            : '#f8fafc'
        context.font = 'bold 11px sans-serif'
        const altitude =
          plane.altitude == null
            ? '?'
            : unitSystem === 'metric'
              ? `${Math.round(plane.altitude * 0.3048)} m`
              : `${plane.altitude.toLocaleString('en-GB')} ft`
        context.fillText(
          `${plane.callsign || plane.icao} (${altitude})`,
          planeX + 9,
          planeY - 3,
        )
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
  }, [planes, rangeKm, selectedIcao, unitSystem])

  return (
    <canvas
      ref={canvasRef}
      className="block h-full w-full"
      role="img"
      aria-label="Radar display showing detected aircraft relative to Coomera"
    />
  )
}
