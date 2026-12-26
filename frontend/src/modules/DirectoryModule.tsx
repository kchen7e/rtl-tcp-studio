import { useEffect, useMemo, useState } from 'react'
import type { FormEvent } from 'react'
import { CircleAlert, RefreshCw, Search } from 'lucide-react'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  fetchCatalogue,
  refreshCatalogue,
} from '../api'
import { MODULATION_OPTIONS, formatFrequency } from '../radio-options'
import type {
  CatalogueEntry,
  CatalogueResponse,
  Modulation,
  RadioConfig,
} from '../types'

interface DirectoryModuleProps {
  config: RadioConfig
  sdrEnabled: boolean
  onTune: (config: RadioConfig) => Promise<void>
}

interface RegionBucket {
  label: string
  countries: Map<string, CatalogueEntry[]>
}

interface ServiceBucket {
  label: string
  regions: Map<string, RegionBucket>
}

interface GroupedService {
  key: string
  label: string
  regions: {
    key: string
    label: string
    countries: { country: string; entries: CatalogueEntry[] }[]
  }[]
}

const SEARCH_DEBOUNCE_MS = 250

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : 'The catalogue request failed.'
}

function timestampText(value: string | null): string {
  if (!value) return 'Never refreshed'
  const date = new Date(value)
  if (Number.isNaN(date.valueOf())) return value
  return date.toLocaleString('en-GB', {
    dateStyle: 'medium',
    timeStyle: 'short',
  })
}

function serviceRank(service: string): number {
  const order = [
    'fm_broadcast',
    'am_broadcast',
    'shortwave',
    'aviation',
    'dab',
    'amateur',
    'marine',
    'weather',
    'licence_free',
    'emergency',
    'business',
    'rail',
    'satellite',
  ]
  const index = order.indexOf(service)
  return index === -1 ? order.length : index
}

function useStoredState(key: string, initialValue: string) {
  const [value, setValue] = useState(() => {
    try {
      return window.localStorage.getItem(key) ?? initialValue
    } catch {
      return initialValue
    }
  })

  useEffect(() => {
    try {
      window.localStorage.setItem(key, value)
    } catch {
      // The filter still works for this page view when storage is unavailable.
    }
  }, [key, value])

  return [value, setValue] as const
}

export function DirectoryModule({
  config,
  sdrEnabled,
  onTune,
}: DirectoryModuleProps) {
  const [data, setData] = useState<CatalogueResponse | null>(null)
  const [isLoading, setIsLoading] = useState(true)
  const [errorMessage, setErrorMessage] = useState<string | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [tuningId, setTuningId] = useState<number | null>(null)
  const [lastTunedEntry, setLastTunedEntry] = useState<{
    id: number
    frequency_hz: number
    modulation: string
  } | null>(null)
  const [serviceFilter, setServiceFilter] = useStoredState(
    'rtl-adsb.radio.service',
    '',
  )
  const [regionFilter, setRegionFilter] = useStoredState(
    'rtl-adsb.radio.region',
    '',
  )
  const [countryFilter, setCountryFilter] = useStoredState(
    'rtl-adsb.radio.country',
    '',
  )
  const [searchInput, setSearchInput] = useStoredState(
    'rtl-adsb.radio.search',
    '',
  )
  const [searchNow, setSearchNow] = useState(0)
  const [reloadVersion, setReloadVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    let request: AbortController | undefined
    let timer: number | undefined

    const load = async () => {
      request = new AbortController()
      try {
        const result = await fetchCatalogue(
          {
            service: serviceFilter || undefined,
            region: regionFilter || undefined,
            country: countryFilter || undefined,
            q: searchInput.trim() || undefined,
            limit: 250,
          },
          request.signal,
        )
        if (cancelled) return
        setData(result)
        setErrorMessage(null)
      } catch (error) {
        if (
          cancelled ||
          (error instanceof DOMException && error.name === 'AbortError')
        ) {
          return
        }
        setErrorMessage(errorText(error))
      } finally {
        if (!cancelled) setIsLoading(false)
      }
    }

    timer = window.setTimeout(
      () => void load(),
      searchInput.trim() ? SEARCH_DEBOUNCE_MS : 0,
    )
    return () => {
      cancelled = true
      request?.abort()
      window.clearTimeout(timer)
    }
  }, [
    serviceFilter,
    regionFilter,
    countryFilter,
    searchInput,
    reloadVersion,
    searchNow,
  ])

  const grouped = useMemo(() => {
    const services = new Map<string, ServiceBucket>()

    for (const entry of data?.entries ?? []) {
      let serviceBucket = services.get(entry.service)
      if (!serviceBucket) {
        serviceBucket = { label: entry.service_label, regions: new Map() }
        services.set(entry.service, serviceBucket)
      }

      let regionBucket = serviceBucket.regions.get(entry.region)
      if (!regionBucket) {
        regionBucket = { label: entry.region_label, countries: new Map() }
        serviceBucket.regions.set(entry.region, regionBucket)
      }

      const countryEntries = regionBucket.countries.get(entry.country)
      if (countryEntries) countryEntries.push(entry)
      else regionBucket.countries.set(entry.country, [entry])
    }

    const result: GroupedService[] = []
    for (const [key, service] of services) {
      result.push({
        key,
        label: service.label,
        regions: Array.from(service.regions, ([regionKey, region]) => ({
          key: regionKey,
          label: region.label,
          countries: Array.from(region.countries, ([country, entries]) => ({
            country,
            entries,
          })),
        })),
      })
    }
    return result.sort((left, right) => serviceRank(left.key) - serviceRank(right.key))
  }, [data])

  const runSearch = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    setSearchNow((value) => value + 1)
  }

  const clearFilters = () => {
    setServiceFilter('')
    setRegionFilter('')
    setCountryFilter('')
    setSearchInput('')
  }

  const refresh = async () => {
    setRefreshing(true)
    setErrorMessage(null)
    try {
      await refreshCatalogue()
      setReloadVersion((version) => version + 1)
    } catch (error) {
      setErrorMessage(errorText(error))
    } finally {
      setRefreshing(false)
    }
  }

  const tuneEntry = async (entry: CatalogueEntry) => {
    if (entry.frequency_hz == null || entry.modulation == null) return
    const nextConfig: RadioConfig = {
      frequency_hz: entry.frequency_hz,
      modulation: entry.modulation as Modulation,
    }
    setTuningId(entry.id)
    setErrorMessage(null)
    try {
      await onTune(nextConfig)
      setLastTunedEntry({
        id: entry.id,
        frequency_hz: nextConfig.frequency_hz,
        modulation: nextConfig.modulation,
      })
    } catch (error) {
      setErrorMessage(errorText(error))
    } finally {
      setTuningId(null)
    }
  }

  const serviceOptions = data?.facets.services ?? []
  const regionOptions = data?.facets.regions ?? []
  const countryOptions = data?.facets.countries ?? []
  const failedSources = data?.sources.filter((source) => source.last_error) ?? []
  const filtered = Boolean(
    serviceFilter || regionFilter || countryFilter || searchInput.trim(),
  )
  const activeEntryId =
    lastTunedEntry &&
    lastTunedEntry.frequency_hz === config.frequency_hz &&
    lastTunedEntry.modulation === config.modulation
      ? lastTunedEntry.id
      : null

  return (
    <section className="flex w-full flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold tracking-tight">
            Frequency directory
          </h2>
          <p className="mt-1 max-w-3xl text-xs leading-relaxed text-muted-foreground">
            Browse public FM, AM, shortwave, aviation, DAB, amateur, marine and
            other fixed channels stored in SQLite. Refresh updates the sources
            listed below. Hong Kong SAR, Macao SAR and Taiwan Province are
            grouped under China (PRC).
          </p>
          <p className="mt-1 max-w-3xl text-[11px] leading-relaxed text-muted-foreground">
            Listings are per transmitter. Distant stations may share a frequency
            and mode, so switching between those rows will not retune a receiver
            already on that frequency.
          </p>
        </div>
        <Button onClick={() => void refresh()} disabled={refreshing}>
          <RefreshCw className={refreshing ? 'animate-spin' : undefined} />
          {refreshing ? 'Refreshing…' : 'Refresh data'}
        </Button>
      </div>

      {errorMessage && (
        <Alert variant="destructive">
          <CircleAlert aria-hidden="true" />
          <AlertTitle>Catalogue request failed</AlertTitle>
          <AlertDescription>{errorMessage}</AlertDescription>
        </Alert>
      )}

      {failedSources.length > 0 && (
        <Alert variant="destructive">
          <CircleAlert aria-hidden="true" />
          <AlertTitle>Some sources failed to refresh</AlertTitle>
          <AlertDescription>
            {failedSources.map((source) => (
              <span key={source.id} className="block">
                {source.label}: {source.last_error}
              </span>
            ))}
          </AlertDescription>
        </Alert>
      )}

      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {data?.sources.map((source) => (
          <div
            key={source.id}
            className="rounded-lg border border-border bg-card/70 px-3 py-2.5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="text-sm font-medium">{source.label}</p>
              <Badge variant="secondary" className="font-mono">
                {source.entry_count.toLocaleString('en-GB')}
              </Badge>
            </div>
            <p className="mt-1 text-[11px] text-muted-foreground">
              {source.last_refresh
                ? `Last refreshed ${timestampText(source.last_refresh)}`
                : 'Not refreshed yet'}
            </p>
          </div>
        ))}
      </div>

      <Card className="bg-card/80">
        <CardHeader>
          <CardTitle>Find a service</CardTitle>
          <CardDescription>
            Narrow the directory by service, region, country or text.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-4">
            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="catalogue-service">Service</Label>
              <Select
                value={serviceFilter || 'all'}
                onValueChange={(value) =>
                  setServiceFilter(value === 'all' ? '' : value)
                }
              >
                <SelectTrigger id="catalogue-service" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                  <SelectItem value="all">All services</SelectItem>
                  {serviceOptions.map((option) => (
                    <SelectItem key={option.value} value={option.value}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="catalogue-region">
                {serviceFilter === 'shortwave' ? 'Target region' : 'Region'}
              </Label>
              <Select
                value={regionFilter || 'all'}
                onValueChange={(value) =>
                  setRegionFilter(value === 'all' ? '' : value)
                }
              >
                <SelectTrigger id="catalogue-region" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                  <SelectItem value="all">All regions</SelectItem>
                  {regionOptions.map((option) => (
                    <SelectItem key={option.value} value={option.value}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="catalogue-country">
                {serviceFilter === 'shortwave'
                  ? 'Origin country'
                  : 'Country / area'}
              </Label>
              <Select
                value={countryFilter || 'all'}
                onValueChange={(value) =>
                  setCountryFilter(value === 'all' ? '' : value)
                }
              >
                <SelectTrigger id="catalogue-country" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                  <SelectItem value="all">All countries</SelectItem>
                  {countryOptions.map((option) => (
                    <SelectItem key={option.value} value={option.value}>
                      {option.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <form className="min-w-0 space-y-1.5" onSubmit={runSearch}>
              <Label htmlFor="catalogue-search">Search</Label>
              <div className="flex gap-2">
                <Input
                  id="catalogue-search"
                  value={searchInput}
                  placeholder="Station, airport, channel…"
                  className="min-w-0 flex-1"
                  onChange={(event) => setSearchInput(event.target.value)}
                />
                <Button
                  type="submit"
                  size="sm"
                  variant="outline"
                  className="shrink-0"
                  aria-label="Search directory"
                >
                  <Search />
                </Button>
              </div>
            </form>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
            <span>
              {data
                ? `Showing ${data.entries.length.toLocaleString('en-GB')} of ${data.total.toLocaleString('en-GB')} entries`
                : 'Loading directory…'}
            </span>
            {filtered && (
              <Button variant="ghost" size="xs" onClick={clearFilters}>
                Clear filters
              </Button>
            )}
          </div>
        </CardContent>
      </Card>

      {isLoading && !data && (
        <p className="py-8 text-center text-sm text-muted-foreground">
          Loading the directory…
        </p>
      )}

      {data && data.total > data.entries.length && (
        <p className="text-xs text-muted-foreground">
          Only the first {data.entries.length.toLocaleString('en-GB')} entries are
          shown. Use the region, country or search filters to narrow the results.
        </p>
      )}

      {data && data.total === 0 && (
        <Card className="border-dashed bg-transparent">
          <CardContent className="py-10 text-center">
            <p className="text-sm font-medium">
              {data.sources.every((source) => source.last_refresh == null)
                ? 'No directory data yet'
                : 'No directory entries match these filters'}
            </p>
            <p className="mt-1 text-xs text-muted-foreground">
              {data.sources.every((source) => source.last_refresh == null)
                ? 'Press Refresh data to download the public schedules and airport frequencies.'
                : 'Try another service, region, country or search term.'}
            </p>
          </CardContent>
        </Card>
      )}

      <div className="space-y-6">
        {grouped.map((service) => (
          <section key={service.key}>
            <div className="mb-2 flex items-center gap-2">
              <h3 className="text-lg font-semibold tracking-tight">{service.label}</h3>
              <Badge variant="secondary">
                {service.regions
                  .flatMap((region) => region.countries)
                  .flatMap((country) => country.entries).length}{' '}
                shown
              </Badge>
            </div>

            {service.key === 'shortwave' && (
              <p className="mb-3 -mt-1 text-[11px] leading-relaxed text-muted-foreground">
                Regions are broadcast target areas. Country headings show the
                broadcaster&apos;s origin country, so a Chinese station aimed at
                Oceania appears under Oceania → China.
              </p>
            )}

            {service.regions.map((region) => (
              <div key={region.key} className="mb-4">
                <h4 className="mb-2 text-xs font-semibold tracking-wide text-muted-foreground uppercase">
                  {service.key === 'shortwave'
                    ? `Target region: ${region.label}`
                    : `Region: ${region.label}`}
                </h4>
                <div className="grid items-start gap-3 xl:grid-cols-2">
                  {region.countries.map(({ country, entries }) => (
                    <Card key={country} className="gap-0 bg-card/70 py-3">
                      <CardHeader className="px-3 pb-2">
                        <CardTitle className="text-sm">{country}</CardTitle>
                        <CardDescription className="text-[11px]">
                          {service.key === 'shortwave' ? 'Origin country' : 'Country'} ·{' '}
                          {entries.length} shown
                        </CardDescription>
                      </CardHeader>
                      <CardContent className="px-3">
                        <div className="divide-y divide-border/70">
                          {entries.map((entry) => (
                            <DirectoryEntry
                              key={entry.id}
                              entry={entry}
                              tuning={tuningId === entry.id}
                              active={activeEntryId === entry.id}
                              tuneDisabled={!sdrEnabled}
                              onTune={() => void tuneEntry(entry)}
                            />
                          ))}
                        </div>
                      </CardContent>
                    </Card>
                  ))}
                </div>
              </div>
            ))}
          </section>
        ))}
      </div>
    </section>
  )
}

interface DirectoryEntryProps {
  entry: CatalogueEntry
  tuning: boolean
  active: boolean
  tuneDisabled: boolean
  onTune: () => void
}

function DirectoryEntry({
  entry,
  tuning,
  active,
  tuneDisabled,
  onTune,
}: DirectoryEntryProps) {
  const metadata = [
    entry.subdivision,
    entry.frequency_hz != null
      ? formatFrequency(entry.frequency_hz)
      : null,
    entry.modulation?.toUpperCase(),
    entry.time_utc ? `UTC ${entry.time_utc}` : null,
    entry.days,
    entry.language ? `Lang ${entry.language}` : null,
    entry.location,
  ]
    .filter(Boolean)
    .join(' · ')
  const modulationSupported =
    entry.modulation != null &&
    MODULATION_OPTIONS.some((option) => option.value === entry.modulation)
  const canTune = entry.frequency_hz != null && modulationSupported

  return (
    <div
      className={`flex items-start justify-between gap-3 py-2.5 ${
        active ? '-mx-2 rounded-md bg-primary/5 px-2' : ''
      }`}
    >
      <div className="min-w-0">
        <p className="text-sm leading-snug font-medium">{entry.title}</p>
        {entry.subtitle && (
          <p className="mt-0.5 text-[11px] leading-snug text-muted-foreground">
            {entry.subtitle}
          </p>
        )}
        <p className="mt-1 text-[11px] leading-snug text-muted-foreground">
          {metadata}
        </p>
        {entry.details && (
          <p
            className="mt-1 line-clamp-2 text-[10px] leading-snug text-muted-foreground"
            title={entry.details}
          >
            {entry.details}
          </p>
        )}
      </div>
      <Button
        size="sm"
        variant="outline"
        className="shrink-0"
        disabled={!canTune || tuneDisabled || tuning || active}
        onClick={onTune}
        aria-pressed={active}
        title={
          tuneDisabled
            ? 'SDR workers are disabled on this server'
            : !modulationSupported
              ? 'This mode cannot be demodulated by the current analogue receiver'
              : active
                ? 'The receiver is already on this frequency and mode'
              : 'Tune the radio to this entry'
        }
      >
        {tuning ? 'Tuning…' : active ? 'Tuned' : 'Tune'}
      </Button>
    </div>
  )
}
