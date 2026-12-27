#!/usr/bin/env node
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'

export function rustFindings(report, status, expected) {
  const { vulnerabilities, settings, warnings } = report
  if (
    !(report.database?.['advisory-count'] > 0) ||
    !(expected > 0) ||
    report.lockfile?.['dependency-count'] !== expected ||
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

function scan(command, args) {
  const run = spawnSync(command, args, {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    maxBuffer: 16 * 1024 * 1024,
  })
  if (run.error) throw run.error
  return { report: JSON.parse(run.stdout), status: run.status }
}

function rust() {
  const lock = readFileSync('Cargo.lock', 'utf8')
  const expected = lock.match(/^\[\[package\]\]$/gm)?.length
  const { report, status } = scan('cargo', ['audit', '--json', '--file', 'Cargo.lock'])
  const issues = rustFindings(report, status, expected)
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

export function checkNpm(report, status, expected) {
  const counts = report.metadata?.vulnerabilities
  if (
    report.auditReportVersion !== 2 ||
    report.error ||
    !(expected > 0) ||
    report.metadata?.dependencies?.total !== expected ||
    !report.vulnerabilities ||
    typeof report.vulnerabilities !== 'object' ||
    Array.isArray(report.vulnerabilities) ||
    counts?.total !== Object.keys(report.vulnerabilities).length
  )
    throw new Error('Incomplete npm audit report')
  const severities = ['info', 'low', 'moderate', 'high', 'critical']
  if (status !== 0 || counts.total || severities.some((k) => counts[k] !== 0)) {
    const details = Object.entries(report.vulnerabilities).map(
      ([name, issue]) => [name, issue.severity, issue.range].join(' '),
    )
    throw new Error(['Resolve npm audit findings before releasing', ...details].join('\n'))
  }
}

function npm() {
  const lock = JSON.parse(readFileSync('web/package-lock.json', 'utf8'))
  const expected = Object.keys(lock.packages).length - 1 // Exclude the web project itself.
  const { report, status } = scan('npm', [
    'audit',
    '--prefix',
    'web',
    '--package-lock-only',
    '--json',
    // npm can return a successful empty report without consulting the registry in offline mode.
    '--no-offline',
    '--include=dev',
    '--include=optional',
    '--include=peer',
    '--audit-level=info',
  ])
  checkNpm(report, status, expected)
  console.log('npm checked', expected, 'packages with no vulnerabilities')
}

// An unsupported runtime must never report success without invoking the scanners.
if (import.meta.main === undefined) throw new Error('Run release checks with the Node version in .node-version')
if (import.meta.main) {
  process.chdir(import.meta.dirname + '/..')
  try {
    rust()
    npm()
  } catch (error) {
    console.error('Release advisory check failed. ' + error.message)
    process.exitCode = 1
  }
}
