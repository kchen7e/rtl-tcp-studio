import { useState, type FormEvent } from 'react'
import {
  CircleAlert,
  LoaderCircle,
  LocateFixed,
  MapPin,
} from 'lucide-react'
import { Popover as PopoverPrimitive } from 'radix-ui'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import type { ObserverLocation } from './types'
import type { ObserverLocationController } from './useObserverLocation'

function formatCoordinate(value: number): string {
  return value.toFixed(6)
}

function parseCoordinate(
  value: string,
  minimum: number,
  maximum: number,
): number | null {
  if (value.trim() === '') return null
  const parsed = Number(value)
  if (!Number.isFinite(parsed) || parsed < minimum || parsed > maximum) {
    return null
  }
  return parsed
}

function formatAccuracy(accuracyMetres: number | null): string | null {
  if (accuracyMetres == null) return null
  if (accuracyMetres < 1_000) {
    return `±${Math.max(1, Math.round(accuracyMetres))} m`
  }
  return `±${(accuracyMetres / 1_000).toFixed(1)} km`
}

function locationSourceLabel(location: ObserverLocation): string {
  switch (location.source) {
    case 'live':
      return 'Live location'
    case 'manual':
      return 'Manual location'
    case 'remembered':
      return 'Last known location'
    default:
      return 'Default location (Coomera)'
  }
}

function locationSummary(
  location: ObserverLocation,
  following: boolean,
  requesting: boolean,
): string {
  if (requesting) return 'Locating…'
  if (following) return 'Live'
  switch (location.source) {
    case 'manual':
      return 'Manual'
    case 'remembered':
      return 'Last known'
    default:
      return 'Coomera'
  }
}

interface LocationControlProps {
  controller: ObserverLocationController
}

export function LocationControl({ controller }: LocationControlProps) {
  const { location, following, requesting, error, isSupported } = controller
  const [open, setOpen] = useState(false)
  const [latitude, setLatitude] = useState(formatCoordinate(location.latitude))
  const [longitude, setLongitude] = useState(formatCoordinate(location.longitude))
  const [formError, setFormError] = useState<string | null>(null)
  const summary = locationSummary(location, following, requesting)
  const accuracy = formatAccuracy(location.accuracyMetres)

  const handleOpenChange = (nextOpen: boolean) => {
    setOpen(nextOpen)
    if (nextOpen) {
      setLatitude(formatCoordinate(location.latitude))
      setLongitude(formatCoordinate(location.longitude))
      setFormError(null)
    }
  }

  const handleManualSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const nextLatitude = parseCoordinate(latitude, -90, 90)
    const nextLongitude = parseCoordinate(longitude, -180, 180)
    if (nextLatitude == null || nextLongitude == null) {
      setFormError(
        'Enter a latitude between -90 and 90, and a longitude between -180 and 180.',
      )
      return
    }

    setFormError(controller.setManualLocation(nextLatitude, nextLongitude))
  }

  return (
    <PopoverPrimitive.Root open={open} onOpenChange={handleOpenChange}>
      <PopoverPrimitive.Trigger asChild>
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="h-7 gap-1 border-primary/25 bg-primary/5 px-2 text-[11px] text-primary sm:px-2.5"
          aria-label={`Receiver location: ${summary}. Open location settings.`}
        >
          {requesting ? (
            <LoaderCircle className="animate-spin" aria-hidden="true" />
          ) : (
            <MapPin aria-hidden="true" />
          )}
          <span>{summary}</span>
        </Button>
      </PopoverPrimitive.Trigger>
      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          align="end"
          sideOffset={8}
          collisionPadding={12}
          className="z-50 max-h-[min(80vh,34rem)] w-[min(92vw,22rem)] overflow-y-auto rounded-xl border border-border bg-popover p-3.5 text-popover-foreground shadow-2xl outline-none"
        >
          <div>
            <h2 className="text-sm leading-tight font-medium text-primary">
              Receiver location
            </h2>
            <p className="mt-1 text-[11px] leading-snug text-muted-foreground">
              The radar centre and aircraft distances use this position.
            </p>
          </div>

          <div className="mt-3 rounded-lg border border-border bg-[#0b1324] px-3 py-2">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-medium text-slate-100">
                {locationSourceLabel(location)}
              </span>
              {accuracy && (
                <span className="text-[10px] text-muted-foreground">
                  {accuracy}
                </span>
              )}
            </div>
            <p className="mt-1 font-mono text-[11px] text-muted-foreground">
              {location.latitude.toFixed(5)}°, {location.longitude.toFixed(5)}°
            </p>
          </div>

          <div className="mt-3">
            {following ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="w-full"
                onClick={controller.stopFollowing}
              >
                <LocateFixed aria-hidden="true" />
                Stop following live location
              </Button>
            ) : isSupported ? (
              <Button
                type="button"
                size="sm"
                className="w-full"
                disabled={requesting}
                onClick={controller.startFollowing}
              >
                {requesting ? (
                  <LoaderCircle className="animate-spin" aria-hidden="true" />
                ) : (
                  <LocateFixed aria-hidden="true" />
                )}
                {requesting ? 'Locating…' : 'Use my location'}
              </Button>
            ) : (
              <p className="text-[11px] leading-snug text-muted-foreground">
                Live location is not supported by this browser. Enter
                coordinates manually below.
              </p>
            )}
          </div>

          {error && (
            <Alert variant="destructive" className="mt-3">
              <CircleAlert aria-hidden="true" />
              <AlertTitle>Location unavailable</AlertTitle>
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          <div className="mt-3 border-t border-border pt-3">
            <div className="flex items-center justify-between gap-2">
              <p className="text-xs font-medium">Manual coordinates</p>
              {location.source !== 'default' && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={controller.resetLocation}
                >
                  Reset
                </Button>
              )}
            </div>
            <form className="mt-2" onSubmit={handleManualSubmit} noValidate>
              <div className="grid grid-cols-2 gap-2">
                <div className="space-y-1">
                  <Label
                    htmlFor="observer-latitude"
                    className="text-[11px] text-muted-foreground"
                  >
                    Latitude
                  </Label>
                  <Input
                    id="observer-latitude"
                    type="number"
                    inputMode="decimal"
                    step="any"
                    min={-90}
                    max={90}
                    value={latitude}
                    onChange={(event) => setLatitude(event.target.value)}
                    className="h-8 font-mono text-xs"
                    aria-invalid={formError ? true : undefined}
                  />
                </div>
                <div className="space-y-1">
                  <Label
                    htmlFor="observer-longitude"
                    className="text-[11px] text-muted-foreground"
                  >
                    Longitude
                  </Label>
                  <Input
                    id="observer-longitude"
                    type="number"
                    inputMode="decimal"
                    step="any"
                    min={-180}
                    max={180}
                    value={longitude}
                    onChange={(event) => setLongitude(event.target.value)}
                    className="h-8 font-mono text-xs"
                    aria-invalid={formError ? true : undefined}
                  />
                </div>
              </div>
              {formError && (
                <p role="alert" className="mt-1.5 text-[11px] text-destructive">
                  {formError}
                </p>
              )}
              <Button
                type="submit"
                variant="outline"
                size="sm"
                className="mt-2 w-full"
              >
                Apply coordinates
              </Button>
            </form>
          </div>

          <p className="mt-3 text-[10px] leading-relaxed text-muted-foreground">
            Stored in this browser only and not sent to the backend. Use the
            location of the receiver and antenna when they differ from this
            device.
          </p>
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  )
}
