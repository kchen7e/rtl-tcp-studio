import { CircleAlert, LoaderCircle, RefreshCw, TriangleAlert } from 'lucide-react'

import { Button } from '@/components/ui/button'
import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import type { ReceiverIssue } from './types'

interface ReceiverNoticeProps {
  issue: ReceiverIssue | null
  className?: string
  onRetry?: () => void
  retrying?: boolean
}

export function ReceiverNotice({
  issue,
  className = '',
  onRetry,
  retrying = false,
}: ReceiverNoticeProps) {
  if (!issue) return null

  const isError = issue.severity === 'error'
  return (
    <Alert
      variant={isError ? 'destructive' : undefined}
      className={`${isError ? '' : 'border-amber-500/40 bg-amber-500/10'} ${className}`.trim()}
    >
      {isError ? (
        <CircleAlert aria-hidden="true" />
      ) : (
        <TriangleAlert aria-hidden="true" />
      )}
      <AlertTitle>
        {isError ? 'Receiver error' : 'Receiver warning'}
      </AlertTitle>
      <AlertDescription>
        <div className="flex flex-wrap items-end justify-between gap-2">
          <div className="min-w-0">
            <span className="block">{issue.message}</span>
            <span className="mt-1 block text-[10px] opacity-80">
              Source: {issue.source}
            </span>
          </div>
          {onRetry && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              className="shrink-0"
              disabled={retrying}
              onClick={onRetry}
            >
              {retrying ? (
                <LoaderCircle className="animate-spin" aria-hidden="true" />
              ) : (
                <RefreshCw aria-hidden="true" />
              )}
              {retrying ? 'Retrying…' : 'Retry receiver'}
            </Button>
          )}
        </div>
      </AlertDescription>
    </Alert>
  )
}
