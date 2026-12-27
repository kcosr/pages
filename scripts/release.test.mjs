import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { checkNpm, gitRegistryEntries, rustFindings } from './release-advisories.mjs'
import { nextVersion } from './release-files.mjs'

const files = ['Cargo.toml', 'Cargo.lock', 'web/package.json', 'web/package-lock.json']
const notes = '### Added\n\n- See [the upgrade guide](docs/operators/postgres.md).'
const log = '# Changelog\n\nAdd changes under `## [Unreleased]`.\n\n## [Unreleased]\n\n' + notes + '\n'

// Exercise a real local Git remote with simulated GitHub and advisory services.
function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'pages-release-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const cwd = join(dir, 'checkout')
  const env = {
    HOME: dir,
    PATH: dir + ':' + process.env.PATH,
    GIT_CONFIG_NOSYSTEM: '1',
    GIT_ALLOW_PROTOCOL: 'file',
  }
  const git = (...args) => execFileSync('git', args, { env, cwd, encoding: 'utf8' }).trim()
  function run(...args) {
    const { status, stdout, stderr } = spawnSync(process.execPath, ['scripts/release.mjs', ...args], {
      cwd,
      env,
      encoding: 'utf8',
    })
    if (status !== 0) throw new Error(stderr)
    return stdout
  }
  const read = (file) => readFileSync(join(cwd, file), 'utf8')
  const write = (file, value) => writeFileSync(join(cwd, file), value)
  for (const path of [...files, 'scripts/release-files.mjs', 'scripts/release.mjs']) {
    mkdirSync(dirname(join(cwd, path)), { recursive: true })
    copyFileSync(join(import.meta.dirname, '..', path), join(cwd, path))
  }
  write(
    'scripts/release-advisories.mjs',
    `import { existsSync } from 'node:fs'
if (existsSync('../advisory')) throw new Error('Open advisory')
`,
  )
  write('CHANGELOG.md', log)
  const current = JSON.parse(read('web/package.json')).version
  const version = nextVersion(current, 'minor')
  const origin = 'https://github.com/kcosr/pages.git'
  // Keep URL inspection real. Redirect only the two transport commands to the
  // disposable bare repository. GIT_ALLOW_PROTOCOL also prohibits network I/O.
  writeFileSync(
    join(dir, 'git'),
    `#!/bin/sh
set -eu
export PATH="\${PATH#*:}"
case "$1" in
  ls-remote|push) exec git -c "url.$HOME/remote.insteadOf=${origin}" "$@" ;;
  *) exec git "$@" ;;
esac
`,
    { mode: 0o755 },
  )
  git('init', '-q', '-b', 'main')
  git('init', '--bare', '-q', '-b', 'main', join(dir, 'remote'))
  git('config', 'user.name', 'Release test')
  git('config', 'user.email', 'test@example.invalid')
  git('remote', 'add', 'origin', origin)
  git('add', '.')
  git('commit', '-qm', 'Initial files')
  git('push', '-q', 'origin', 'main')
  git('switch', '-qc', 'release')
  writeFileSync(
    join(dir, 'gh'),
    `#!/bin/sh
set -eu
case "$1 $4" in
  "api user") echo '{"id":123,"login":"example"}' ;;
  "api repos/kcosr/pages/releases?per_page=100")
    if [ -f ../existing ]; then cat ../existing; fi ;;
  "release --repo")
    test "$2" = create
    test "$5" = github.com/kcosr/pages
    test "$6" = --verify-tag
    test "$9" = --notes-file
    test "\${10}" = -
    test ! -f ../fail || exit 1
    cat > ../notes ;;
  *) exit 2 ;;
esac
`,
    { mode: 0o755 },
  )
  return { git, run, read, write, version }
}

test('stable versions increase numerically and reset lower components', () => {
  assert.equal(nextVersion('0.3.9', 'patch'), '0.3.10')
  assert.equal(nextVersion('0.3.9', 'minor'), '0.4.0')
  assert.equal(nextVersion('0.3.9', 'major'), '1.0.0')
  assert.equal(nextVersion('0.3.9', '0.10.0'), '0.10.0')
  for (const v of ['0.3.9', '0.3.8', '0.4', '0.04.0', '0.4.0-dev', 'v0.4.0', '0.4.-1', '10000000000000000000.0.0'])
    assert.throws(() => nextVersion('0.3.9', v))
})

test('verify all product versions and reject malformed or inconsistent release notes', (t) => {
  const { read, write, run } = fixture(t)
  run('check')
  for (const path of files) {
    const original = read(path)
    write(
      path,
      original.replace(/(version = "|"version": ")\d+\.\d+\.\d+/g, (_, prefix) => prefix + '99.99.99'),
    )
    assert.throws(() => run('check'))
    write(path, original)
  }
  const lock = 'web/package-lock.json'
  const savedLock = read(lock)
  write(
    lock,
    savedLock.replace(/(      "version": ")\d+\.\d+\.\d+/, (_, prefix) => prefix + '99.99.99'),
  )
  assert.throws(() => run('check'), /package-lock/)
  write(lock, savedLock)
  for (const invalid of [
    log + notes,
    log + '\n## [Unreleased]\n',
    log + '\n### Changed\n',
    log + '\n## [1.0.0] - 2026-02-30\n' + notes,
  ]) {
    write('CHANGELOG.md', invalid)
    assert.throws(() => run('check'), /changelog|release notes/i)
  }
})

test('preview is read-only and preparation updates notes and locks exactly once', (t) => {
  const { run, read, write, git, version } = fixture(t)
  assert.match(run('prepare', 'minor', '--dry-run'), /upgrade guide/)
  assert.equal(git('status', '--porcelain'), '')
  write('stray.txt', 'untracked')
  assert.throws(() => run('prepare', 'minor'), /pending edits/)
  git('add', 'stray.txt')
  git('commit', '-qm', 'Test fixture')
  run('prepare', version)
  run('check')
  assert.deepEqual(git('diff', '--name-only').split('\n').sort(), [...files, 'CHANGELOG.md'].sort())
  assert.equal(JSON.parse(read('web/package-lock.json')).packages[''].version, version)
  assert.ok(read('CHANGELOG.md').includes('## [Unreleased]\n\n## [' + version + '] - '))
  assert.ok(read('CHANGELOG.md').endsWith(notes + '\n'))
  git('commit', '-qam', 'Prepare release')
  assert.throws(() => run('prepare', 'patch'), /No Unreleased/)
  assert.throws(() => run('publish', version), /from main/)
  assert.equal(git('tag'), '')
})

test('publish checks the merged commit, retries after a tag push and never overwrites a release', (t) => {
  const { run, write, git, read, version } = fixture(t)
  const publish = (...args) => run('publish', version, ...args)
  const tag = 'v' + version
  assert.throws(() => publish(), /prepared version/)
  run('prepare', 'minor')
  git('commit', '-qam', 'Release')
  git('switch', '-q', 'main')
  git('merge', '-q', '--no-ff', 'release', '-m', 'Merge release PR')
  assert.throws(() => publish(), /origin\/main/)
  git('push', '-q', 'origin', 'main')
  assert.throws(() => run('prepare', 'patch'), /release branch/)
  git('tag', tag, 'HEAD^')
  assert.throws(() => publish(), /annotated/)
  git('tag', '-d', tag)
  git('tag', '-a', tag, '-m', 'Pages ' + tag)
  assert.throws(() => publish(), /no-reply/)
  git('tag', '-d', tag)
  write('../advisory', '')
  assert.throws(() => publish('--dry-run'), /Open advisory/)
  assert.throws(() => publish(), /Open advisory/)
  assert.equal(git('tag'), '')
  assert.equal(git('ls-remote', '--tags', 'origin'), '')
  rmSync(join(git('rev-parse', '--show-toplevel'), '../advisory'))
  assert.match(publish('--dry-run'), /Would publish/)
  assert.equal(git('tag'), '')
  assert.equal(git('ls-remote', '--tags', 'origin'), '')
  write('../fail', '')
  assert.throws(() => publish())
  const oid = git('rev-parse', tag)
  assert.equal(git('rev-parse', tag + '^{}'), git('rev-parse', 'HEAD'))
  assert.equal(git('cat-file', '-t', tag), 'tag')
  assert.match(git('cat-file', '-p', tag), /123\+example@users\.noreply\.github\.com/)
  assert.ok(git('ls-remote', '--tags', 'origin').includes(oid))
  git('commit', '-q', '--allow-empty', '-m', 'main advances')
  git('push', '-q', 'origin', 'main')
  assert.throws(() => publish(), /Remote tag/)
  git('switch', '-q', '--detach', tag)
  write('../existing', '{"name":"other"}')
  assert.throws(() => publish(), /differs/)
  write('../existing', '{"name":"first"}\n{"name":"second"}')
  assert.throws(() => publish(), /Expected one GitHub release/)
  write('../existing', '')
  rmSync(join(git('rev-parse', '--show-toplevel'), '../fail'))
  publish()
  const body = read('../notes').trim()
  assert.equal(body, notes.replace('](docs/', '](https://github.com/kcosr/pages/blob/' + tag + '/docs/'))
  write('../existing', JSON.stringify({ name: tag, body, html_url: 'https://example.invalid' }))
  assert.match(publish(), /Already published/)
  assert.equal(oid, git('rev-parse', tag))
  assert.equal(git('status', '--porcelain'), '')
})

test('only the first release can date the existing version', (t) => {
  const { git, read, run, write } = fixture(t)
  const current = JSON.parse(read('web/package.json')).version
  run('prepare', current)
  assert.equal(git('diff', '--name-only'), 'CHANGELOG.md')
  run('check')
  write('CHANGELOG.md', read('CHANGELOG.md').replace('## [Unreleased]', '## [Unreleased]\n\n' + notes))
  git('commit', '-qam', 'First release and more changes')
  assert.throws(() => run('prepare', current), /newer/)
})

test('publish checks the effective push destination and the identity on a pushed tag', (t) => {
  const { git, run, version } = fixture(t)
  run('prepare', version)
  git('commit', '-qam', 'Prepare release')
  git('switch', '-q', 'main')
  git('merge', '-q', '--ff-only', 'release')
  git('push', '-q', 'origin', 'main')
  const rewrite = 'url.https://example.invalid/.pushInsteadOf'
  git('config', rewrite, 'https://github.com/')
  assert.throws(() => run('publish', version, '--dry-run'), /origin URL/)
  git('config', '--unset', rewrite)
  const tag = 'v' + version
  git('tag', '-a', tag, '-m', 'Pages ' + tag)
  git('push', '-q', 'origin', 'refs/tags/' + tag)
  assert.throws(() => run('publish', version), /no-reply/)
  git('tag', '-d', tag)
  assert.throws(() => run('publish', version), /Fetch main and tags/)
})

test('publishing behind an existing release tag is refused', (t) => {
  const { git, run, version } = fixture(t)
  run('prepare', version)
  git('commit', '-qam', 'Prepare release')
  git('switch', '-q', 'main')
  git('merge', '-q', '--ff-only', 'release')
  git('tag', '-a', 'v99.0.0', '-m', 'Newer')
  git('push', '-q', 'origin', 'main', 'refs/tags/v99.0.0')
  assert.throws(() => run('publish', version), /newer tag/)
})

test('signed release tags preserve the signing policy and require local verification on retry', (t) => {
  const { git, read, write, run, version } = fixture(t)
  const home = dirname(git('rev-parse', '--show-toplevel'))
  const key = join(home, 'signing-key')
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'fixture', '-f', key], {
    env: { HOME: home, PATH: process.env.PATH },
  })
  const signer = 'fixture ' + read('../signing-key.pub')
  write('../allowed', signer)
  git('config', 'user.signingKey', key)
  git('config', 'gpg.format', 'ssh')
  git('config', 'gpg.ssh.allowedSignersFile', join(home, 'allowed'))
  git('config', 'tag.gpgSign', 'true')
  run('prepare', version)
  git('commit', '-qam', 'Release')
  git('switch', '-q', 'main')
  git('merge', '-q', '--ff-only', 'release')
  git('push', '-q', 'origin', 'main')
  run('publish', version)
  assert.match(git('cat-file', '-p', 'v' + version), /BEGIN SSH SIGNATURE/)
  write('../allowed', '')
  assert.throws(() => run('publish', version, '--dry-run'))
  write('../allowed', signer)
  assert.match(run('publish', version, '--dry-run'), /Would publish/)
})

test('a filtered or incomplete advisory scan is a failed scan', () => {
  const report = {
    database: { 'advisory-count': 100 },
    lockfile: { 'dependency-count': 5 },
    settings: {
      ignore: [],
      severity: null,
      target_arch: [],
      target_os: [],
      informational_warnings: ['unsound', 'unmaintained'],
    },
    vulnerabilities: { list: [], count: 0, found: false },
    warnings: {},
  }
  assert.deepEqual(rustFindings(report, 0, 5), [])
  assert.throws(() => rustFindings(report, 0, 6))
  assert.throws(() => rustFindings(report, 1, 5))
  assert.throws(() => rustFindings({ ...report, database: {} }, 0, 5))
  assert.throws(() => rustFindings({ ...report, settings: { ...report.settings, ignore: ['an-id'] } }, 0, 5))
  assert.throws(() =>
    rustFindings({ ...report, settings: { ...report.settings, informational_warnings: ['unsound'] } }, 0, 5),
  )
  report.vulnerabilities = { list: [{}], count: 1, found: true }
  assert.equal(rustFindings(report, 1, 5).length, 1)
  report.vulnerabilities.list = []
  assert.throws(() => rustFindings(report, 1, 5))
})

test('Git dependencies get a second advisory check by their registry name and version', () => {
  const git = 'source = "git+https://example.invalid/repo?rev=abc#abc"'
  const registry = 'source = "registry+https://github.com/rust-lang/crates.io-index"'
  const entry = (name, source) => '[[package]]\nname = "' + name + '"\nversion = "4.1.0"\n' + source + '\n'
  const lock = [
    'version = 4',
    entry('local', ''),
    entry('one', git) + 'dependencies = ["normal"]\n',
    entry('normal', registry),
    entry('two', git),
  ].join('\n')
  assert.deepEqual(gitRegistryEntries(lock), [entry('one', registry), entry('two', registry)])
  assert.deepEqual(gitRegistryEntries(entry('normal', registry)), [])
  assert.throws(() => gitRegistryEntries('[[package]]\n' + git), /Missing name or version/)
})

test('npm audit must cover the lockfile and reject even informational findings', () => {
  const report = {
    auditReportVersion: 2,
    metadata: {
      dependencies: { total: 3 },
      vulnerabilities: { info: 0, low: 0, moderate: 0, high: 0, critical: 0, total: 0 },
    },
    vulnerabilities: {},
  }
  checkNpm(report, 0, 3)
  assert.throws(() => checkNpm(report, 1, 3))
  assert.throws(() => checkNpm(report, 0, 4))
  assert.throws(() => checkNpm({ ...report, error: {} }, 0, 3))
  assert.throws(() => checkNpm({ ...report, vulnerabilities: [] }, 0, 3))
  report.metadata.vulnerabilities.info = 1
  report.metadata.vulnerabilities.total = 1
  report.vulnerabilities.example = { severity: 'info', range: '<1' }
  assert.throws(() => checkNpm(report, 0, 3))
})
