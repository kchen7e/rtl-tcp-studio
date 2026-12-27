export const RADAR_BACKGROUND = '#070d19'
export const RADAR_SELECTED = '#facc15'
export const RADAR_SELECTED_STALE = '#a16207'
export const RADAR_STALE = '#64748b'

export function radarColour(
  base: string,
  stale: boolean,
  selected: boolean,
): string {
  if (selected) return stale ? RADAR_SELECTED_STALE : RADAR_SELECTED
  if (stale) return RADAR_STALE
  return base
}

export function drawSelectionRing(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  stale: boolean,
  selected: boolean,
) {
  if (!selected) return
  context.strokeStyle = stale ? '#ca8a04' : RADAR_SELECTED
  context.lineWidth = 1.5
  context.beginPath()
  context.arc(x, y, 12, 0, Math.PI * 2)
  context.stroke()
}

export function drawTargetLabel(
  context: CanvasRenderingContext2D,
  label: string,
  x: number,
  y: number,
  stale: boolean,
  selected: boolean,
) {
  context.fillStyle = selected
    ? stale
      ? '#ca8a04'
      : '#fef08a'
    : stale
      ? RADAR_STALE
      : '#f8fafc'
  context.font = 'bold 11px sans-serif'
  context.fillText(label, x + 10, y - 3)
}
