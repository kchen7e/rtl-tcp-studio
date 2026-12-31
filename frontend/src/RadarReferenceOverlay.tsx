export function RadarReferenceOverlay({ error }: { error: string | null }) {
  return (
    <>
      <span className="pointer-events-none absolute right-3 bottom-3 rounded bg-[#070d19]/85 px-1.5 py-0.5 text-[10px] text-muted-foreground">
        © OpenStreetMap contributors
      </span>
      {error && (
        <p
          role="status"
          title={error}
          className="pointer-events-none absolute top-3.5 left-3.5 rounded-md border border-amber-500/40 bg-[#070d19]/85 px-2 py-1 text-[10px] text-amber-300"
        >
          Reference labels unavailable
        </p>
      )}
    </>
  )
}
