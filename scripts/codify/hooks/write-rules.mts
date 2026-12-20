import type { HookViolation } from './rules.mts'
import {
  TIMELESS_HISTORICAL_ARCHIVE_RE,
  isTimelessDocPath,
  scanTimelessDocsText,
} from '../timeless/rules.mts'

export interface ProtectedOutputDirRule {
  dir: string
  ext: string
  recursive?: boolean | undefined
}

const SOURCE_INVARIANT_RULES: ReadonlyArray<{
  pattern: RegExp
  message: string
  guidance: string
}> = [
  {
    pattern: /from\s+['"]node:fs\/promises['"]/u,
    message: 'Importing `node:fs/promises` violates repo oxlint policy.',
    guidance: 'Use synchronous `node:fs` helpers unless explicitly exempt.',
  },
  {
    pattern: /\/\/\s*(?:TODO|FIXME)\b/u,
    message: 'TODO/FIXME comments are forbidden by `nwsapi/no-todo-comments`.',
    guidance: 'Resolve the work or track it in a formal issue/plan.',
  },
  {
    pattern: /\bdebugger\s*;?/u,
    message: '`debugger` statements are forbidden in source and script files.',
    guidance: 'Remove the `debugger` statement before writing.',
  },
]

export function isGeneratedPath(relPath: string): boolean {
  return /(?:^|\/)[^/]+\.generated\.[^/]+$/u.test(relPath)
}

export function matchesOutputDirRule(
  relPath: string,
  rules: readonly ProtectedOutputDirRule[],
): boolean {
  const normalized = relPath.replace(/\\/g, '/').replace(/^\.\//, '')
  return rules.some(rule => {
    const prefix = `${rule.dir.replace(/\\/g, '/').replace(/\/$/, '')}/`
    if (!normalized.startsWith(prefix) || !normalized.endsWith(rule.ext)) {
      return false
    }
    return rule.recursive || !normalized.slice(prefix.length).includes('/')
  })
}

export function evaluateWriteContentRules(
  normalizedPath: string,
  content: string,
): HookViolation[] {
  if (!content) {
    return []
  }
  const violations: HookViolation[] = []
  if (
    isTimelessDocPath(normalizedPath) &&
    !TIMELESS_HISTORICAL_ARCHIVE_RE.test(normalizedPath)
  ) {
    const timelessHits = scanTimelessDocsText(normalizedPath, content)
    if (timelessHits.length > 0) {
      const first = timelessHits[0]!
      violations.push({
        rule: 'timeless-docs',
        message: `${normalizedPath}:${first.line}: ${first.message}`,
        guidance:
          'Write evergreen present-tense documentation without dates, stage/wave labels, or temporal qualifiers.',
      })
    }
  }
  const isRepoTs =
    (normalizedPath.startsWith('src/') ||
      normalizedPath.startsWith('scripts/')) &&
    normalizedPath.endsWith('.mts')
  if (isRepoTs) {
    for (const rule of SOURCE_INVARIANT_RULES) {
      if (rule.pattern.test(content)) {
        violations.push({
          rule: 'source-invariants',
          message: `${normalizedPath}: ${rule.message}`,
          guidance: rule.guidance,
        })
      }
    }
  }
  return violations
}

const PLAN_FILENAME_RE = /(?:^|\/)(?:PLAN\.md|[^/]+-plan\.md)$/iu
const REPORT_FILENAME_RE =
  /(?:^|\/)(?:REPORT\.md|[^/]+-(?:report|audit)\.md)$/iu
const ALLOWED_PLAN_PREFIXES = [
  '.claude/plans/',
  'docs/repo/',
  'docs/fleet/',
  '.cache/',
]
const ALLOWED_REPORT_PREFIXES = [
  'docs/repo/',
  'docs/fleet/',
  '.cache/',
  '.claude/reports/',
]

export function evaluatePathLocationRules(normalized: string): HookViolation[] {
  const violations: HookViolation[] = []
  if (
    PLAN_FILENAME_RE.test(normalized) &&
    !ALLOWED_PLAN_PREFIXES.some(prefix => normalized.startsWith(prefix))
  ) {
    violations.push({
      rule: 'plan-location',
      message: `Plan document "${normalized}" is outside allowed plan directories.`,
      guidance:
        'Store plans under `.claude/plans/`, `.cache/`, or `docs/repo/` rather than repository root.',
    })
  }
  if (
    REPORT_FILENAME_RE.test(normalized) &&
    !ALLOWED_REPORT_PREFIXES.some(prefix => normalized.startsWith(prefix))
  ) {
    violations.push({
      rule: 'report-location',
      message: `Report document "${normalized}" is outside allowed report directories.`,
      guidance:
        'Store maintained reports under `docs/repo/` or transient captures under `.cache/`.',
    })
  }
  return violations
}

export function evaluateWriteRules(
  relPath: string,
  scriptOutputs: readonly string[] = [],
  content?: string | undefined,
): HookViolation[] {
  const normalized = relPath.replace(/\\/g, '/').replace(/^\.\//, '')
  if (!normalized) {
    return []
  }
  const violations: HookViolation[] = []
  if (scriptOutputs.includes(normalized) || isGeneratedPath(normalized)) {
    violations.push({
      rule: 'script-output-write',
      message: `Direct edit/write to generated output "${normalized}" is blocked.`,
      guidance:
        'Update its owning .mts generator in .config/script-outputs.json and regenerate it.',
    })
  }
  violations.push(...evaluatePathLocationRules(normalized))
  if (content) {
    violations.push(...evaluateWriteContentRules(normalized, content))
  }
  return violations
}
