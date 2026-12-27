import type { RadarPlot, RadarView } from './RadarCanvas'
import {
  RADAR_BACKGROUND,
  drawSelectionRing,
  drawTargetLabel,
  radarColour,
} from './radar-style'
import type { Vessel } from './types'
import { vesselDisplayName } from './vessel-format'

function drawVessel(
  context: CanvasRenderingContext2D,
  vessel: Vessel,
  view: RadarView,
) {
  const isAid = vessel.kind === 'aid_to_navigation'
  const colour = radarColour(
    isAid ? '#c084fc' : '#2dd4bf',
    vessel.stale,
    view.selected,
  )
  const speed = vessel.speed_over_ground_knots
  const isUnderway = !isAid && speed != null && speed >= 0.5

  if (
    isUnderway &&
    vessel.course_over_ground_degrees != null
  ) {
    const bearing = (vessel.course_over_ground_degrees * Math.PI) / 180
    const vectorLength = Math.min(30, Math.max(10, speed * 2.5))

    context.save()
    context.globalAlpha = vessel.stale ? 0.5 : view.selected ? 0.9 : 0.65
    context.strokeStyle = colour
    context.lineWidth = view.selected ? 2.5 : 1.5
    context.beginPath()
    context.moveTo(
      view.x + Math.sin(bearing) * 9,
      view.y - Math.cos(bearing) * 9,
    )
    context.lineTo(
      view.x + Math.sin(bearing) * vectorLength,
      view.y - Math.cos(bearing) * vectorLength,
    )
    context.stroke()
    context.restore()
  }

  drawSelectionRing(context, view.x, view.y, vessel.stale, view.selected)

  context.save()
  context.translate(view.x, view.y)
  if (!isAid) {
    const orientation =
      vessel.heading_degrees ?? vessel.course_over_ground_degrees ?? 0
    context.rotate((orientation * Math.PI) / 180)
  }
  context.fillStyle = colour
  context.beginPath()
  if (isAid) {
    context.moveTo(0, -6)
    context.lineTo(5, 0)
    context.lineTo(0, 6)
    context.lineTo(-5, 0)
  } else {
    context.moveTo(0, -8)
    context.lineTo(4.8, -1.5)
    context.lineTo(4.2, 6)
    context.lineTo(-4.2, 6)
    context.lineTo(-4.8, -1.5)
  }
  context.closePath()
  context.fill()
  if (isAid) {
    context.fillStyle = RADAR_BACKGROUND
    context.beginPath()
    context.arc(0, 0, 1.4, 0, Math.PI * 2)
    context.fill()
  }
  context.restore()

  const speedLabel = isUnderway ? ` (${speed.toFixed(1)} kn)` : ''
  drawTargetLabel(
    context,
    `${vesselDisplayName(vessel)}${speedLabel}`,
    view.x,
    view.y,
    vessel.stale,
    view.selected,
  )
}

export function vesselRadarPlot(
  vessels: Vessel[],
  selectedMmsi: number | null,
): RadarPlot<Vessel> {
  return {
    targets: vessels,
    selectedId: selectedMmsi == null ? null : String(selectedMmsi),
    id: (vessel) => String(vessel.mmsi),
    position: (vessel) =>
      vessel.latitude == null || vessel.longitude == null
        ? null
        : { latitude: vessel.latitude, longitude: vessel.longitude },
    draw: drawVessel,
  }
}
