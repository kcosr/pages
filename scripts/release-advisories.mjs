#!/usr/bin/env node
import { execFileSync, spawnSync } from 'node:child_process'

export function findings(report, status) {
  const { vulnerabilities, settings, warnings } = report
  if (
    !(report.database?.['advisory-count'] > 0) ||
    !(report.lockfile?.['dependency-count'] > 0) ||
    settings?.ignore?.length !== 0 ||
    settings.severity !== null ||
    settings.target_arch?.length !== 0 ||
    settings.target_os?.length !== 0 ||
    !settings.informational_warnings?.includes('unsound') ||
    !settings.informational_warnings.includes('unmaintained') ||
    !Array.isArray(vulnerabilities?.list) ||
    vulnerabilities.count !== vulnerabilities.list.length ||
    vulnerabilities.found !== Boolean(vulnerabilities.count) ||
    status !== (vulnerabilities.found ? 1 : 0) ||
    !warnings ||
    Array.isArray(warnings) ||
    typeof warnings !== 'object'
  )
    throw new Error('Incomplete, filtered or unsuccessful RustSec scan')
  return vulnerabilities.list
}

function rust() {
  const run = spawnSync('cargo', ['audit', '--json', '--file', 'Cargo.lock'], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    maxBuffer: 16 * 1024 * 1024,
  })
  if (run.error) throw run.error
  const report = JSON.parse(run.stdout)
  const issues = findings(report, run.status)
  let blocked = issues.length > 0
  for (const [kind, entries] of Object.entries(report.warnings)) {
    for (const item of entries) {
      console.warn(kind, item.package.name, item.package.version, item.advisory?.id ?? '')
      if (kind === 'unsound') blocked = true
    }
  }
  for (const item of issues) {
    console.error(item.advisory.id, item.package.name, item.package.version, item.advisory.title)
  }
  if (blocked) throw new Error('Resolve Rust advisories before releasing')
  console.log('RustSec checked', report.lockfile['dependency-count'], 'packages with no vulnerabilities')
}

if (import.meta.main) {
  process.chdir(import.meta.dirname + '/..')
  try {
    rust()
    execFileSync(
      'npm',
      [
        'audit',
        '--prefix',
        'web',
        '--package-lock-only',
        '--include=dev',
        '--include=optional',
        '--audit-level=low',
      ],
      { stdio: 'inherit' },
    )
  } catch (error) {
    console.error('Release advisory check failed. ' + error.message)
    process.exitCode = 1
  }
}
