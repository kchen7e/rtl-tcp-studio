import type { RadarPlot, RadarView } from './RadarCanvas'
import {
  drawSelectionRing,
  drawTargetLabel,
  radarColour,
} from './radar-style'
import type { Plane, UnitSystem } from './types'

function drawAircraft(
  context: CanvasRenderingContext2D,
  plane: Plane,
  view: RadarView,
  unitSystem: UnitSystem,
) {
  const colour = radarColour('#38bdf8', plane.stale, view.selected)

  if (plane.trail.length > 1) {
    context.setLineDash(plane.stale ? [4, 4] : [])
    context.strokeStyle = view.selected
      ? plane.stale
        ? '#a16207'
        : '#facc15'
      : plane.stale
        ? 'rgba(100, 116, 139, 0.65)'
        : 'rgba(56, 189, 248, 0.55)'
    context.lineWidth = view.selected ? 2.5 : 1.5
    context.beginPath()

    plane.trail.forEach((point, index) => {
      const trailPoint = view.project(point[0], point[1])
      if (index === 0) {
        context.moveTo(trailPoint.x, trailPoint.y)
      } else {
        context.lineTo(trailPoint.x, trailPoint.y)
      }
    })
    context.stroke()
    context.setLineDash([])
  }

  drawSelectionRing(context, view.x, view.y, plane.stale, view.selected)

  context.save()
  context.translate(view.x, view.y)
  context.rotate(((plane.track ?? 0) * Math.PI) / 180)
  context.fillStyle = colour
  context.beginPath()
  context.moveTo(0, -9)
  context.lineTo(6, 7)
  context.lineTo(0, 4)
  context.lineTo(-6, 7)
  context.closePath()
  context.fill()
  context.restore()

  const altitude =
    plane.altitude == null
      ? '?'
      : unitSystem === 'metric'
        ? `${Math.round(plane.altitude * 0.3048)} m`
        : `${plane.altitude.toLocaleString('en-GB')} ft`
  drawTargetLabel(
    context,
    `${plane.callsign || plane.icao} (${altitude})`,
    view.x,
    view.y,
    plane.stale,
    view.selected,
  )
}

export function aircraftRadarPlot(
  planes: Plane[],
  selectedIcao: string | null,
  unitSystem: UnitSystem,
): RadarPlot<Plane> {
  return {
    targets: planes,
    selectedId: selectedIcao,
    id: (plane) => plane.icao,
    position: (plane) =>
      plane.latitude == null || plane.longitude == null
        ? null
        : { latitude: plane.latitude, longitude: plane.longitude },
    draw: (context, plane, view) =>
      drawAircraft(context, plane, view, unitSystem),
  }
}
