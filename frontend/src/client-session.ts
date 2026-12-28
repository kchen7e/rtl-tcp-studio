let activeClientToken: string | null = null

export function setActiveClientToken(token: string | null) {
  activeClientToken = token
}

export function getActiveClientToken(): string | null {
  return activeClientToken
}

export function clientStreamUrl(path: string): string {
  if (!activeClientToken) return path
  const separator = path.includes('?') ? '&' : '?'
  return `${path}${separator}client=${encodeURIComponent(activeClientToken)}`
}
