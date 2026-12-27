import { CircleAlert, TriangleAlert } from 'lucide-react'

import {
  Alert,
  AlertDescription,
  AlertTitle,
} from '@/components/ui/alert'
import type { ReceiverIssue } from './types'

interface ReceiverNoticeProps {
  issue: ReceiverIssue | null
  className?: string
}

export function ReceiverNotice({
  issue,
  className = '',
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
        <p>{issue.message}</p>
        <p className="mt-1 text-[10px] opacity-80">Source: {issue.source}</p>
      </AlertDescription>
    </Alert>
  )
}
