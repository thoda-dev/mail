import { describe, expect, it } from 'vitest'
// @ts-expect-error -- plain ESM script, run by Node in the workflow without a build step
import { compareSemver, pickManifests } from '../scripts/updater-manifests.mjs'

const release = (tagName: string, extra: Partial<{ isPrerelease: boolean, isDraft: boolean }> = {}) => ({
  tagName,
  isPrerelease: tagName.includes('-'),
  isDraft: false,
  ...extra,
})

describe('compareSemver', () => {
  it('follows SemVer precedence', () => {
    const ordered = [
      '0.1.0',
      '0.1.1',
      '0.2.0-alpha',
      '0.2.0-alpha.1',
      '0.2.0-alpha.beta',
      '0.2.0-beta',
      '0.2.0-beta.2',
      '0.2.0-beta.11',
      '0.2.0-rc.1',
      '0.2.0',
      '0.10.0',
      '1.0.0',
    ]
    for (let i = 0; i < ordered.length - 1; i++) {
      expect(compareSemver(ordered[i], ordered[i + 1]), `${ordered[i]} < ${ordered[i + 1]}`).toBeLessThan(0)
      expect(compareSemver(ordered[i + 1], ordered[i])).toBeGreaterThan(0)
    }
    expect(compareSemver('1.2.3', '1.2.3')).toBe(0)
    expect(compareSemver('1.2.3+build.1', '1.2.3')).toBe(0)
  })
})

describe('pickManifests', () => {
  it('keeps the beta channel on a newer beta when an older stable fix is published', () => {
    const picked = pickManifests([release('v0.1.1'), release('v0.2.0-beta.1'), release('v0.1.0')])
    expect(picked).toEqual({ stable: 'v0.1.1', beta: 'v0.2.0-beta.1' })
  })

  it('keeps the stable channel on the newest version when a fix for an older line is published', () => {
    const picked = pickManifests([release('v0.1.5'), release('v0.2.0'), release('v0.1.0')])
    expect(picked).toEqual({ stable: 'v0.2.0', beta: 'v0.2.0' })
  })

  it('moves beta users to a stable release that supersedes their beta', () => {
    const picked = pickManifests([release('v0.2.0-beta.3'), release('v0.2.0')])
    expect(picked).toEqual({ stable: 'v0.2.0', beta: 'v0.2.0' })
  })

  it('ignores drafts, the manifests release and anything that is not a version tag', () => {
    const picked = pickManifests([
      release('v0.1.0'),
      release('v0.3.0', { isDraft: true }),
      release('updater'),
      release('vnext'),
    ])
    expect(picked).toEqual({ stable: 'v0.1.0', beta: 'v0.1.0' })
  })

  it('never offers a version marked as a prerelease on the stable channel', () => {
    const picked = pickManifests([release('v0.1.0'), release('v0.2.0', { isPrerelease: true })])
    expect(picked).toEqual({ stable: 'v0.1.0', beta: 'v0.2.0' })
  })

  it('leaves a channel empty when nothing qualifies', () => {
    expect(pickManifests([release('v0.1.0-beta.1')])).toEqual({ stable: null, beta: 'v0.1.0-beta.1' })
    expect(pickManifests([])).toEqual({ stable: null, beta: null })
  })
})
