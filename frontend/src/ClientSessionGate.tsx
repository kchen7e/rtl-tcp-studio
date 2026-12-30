import { CircleAlert, LoaderCircle, RadioTower } from 'lucide-react'

import { Button } from '@/components/ui/button'
import type { ReceiverConnectionStatus } from './useReceiverConnection'

interface ClientSessionGateProps {
  status: ReceiverConnectionStatus
  onRetry: () => void
}

export function ClientSessionGate({
  status,
  onRetry,
}: ClientSessionGateProps) {
  if (status === 'active') return null

  const busy = status === 'busy'
  const reconnecting = status === 'reconnecting'
  const title = busy
    ? 'Receiver already in use'
    : reconnecting
      ? 'Receiver connection lost'
      : 'Connecting to receiver'
  const description = busy
    ? 'This receiver can only be controlled from one tab or device at a time. Close the other UI to continue.'
    : reconnecting
      ? 'Reconnecting to the receiver session. Controls are paused until the connection returns.'
      : 'Checking whether the receiver is available.'

  return (
    <main className="grid min-h-dvh place-items-center bg-background px-5 py-8 text-foreground">
      <section
        role="status"
        aria-live="polite"
        className="w-full max-w-md rounded-xl border border-border bg-card p-6 text-center shadow-2xl"
      >
        <span className="mx-auto grid size-11 place-items-center rounded-full bg-primary/10 text-primary">
          {busy ? (
            <CircleAlert className="size-5" aria-hidden="true" />
          ) : (
            <LoaderCircle
              className="size-5 animate-spin"
              aria-hidden="true"
            />
          )}
        </span>
        <p className="mt-4 text-[10px] font-medium tracking-[0.18em] text-primary uppercase">
          RTL-TCP Studio
        </p>
        <h1 className="mt-1 text-lg font-medium text-slate-50">{title}</h1>
        <p className="mt-2 text-sm leading-relaxed text-muted-foreground">
          {description}
        </p>
        {(busy || reconnecting) && (
          <>
            <Button type="button" className="mt-5" onClick={onRetry}>
              <RadioTower aria-hidden="true" />
              Retry now
            </Button>
            {busy && (
              <p className="mt-3 text-[11px] text-muted-foreground">
                This screen retries automatically when the other client closes.
              </p>
            )}
          </>
        )}
      </section>
    </main>
  )
}
