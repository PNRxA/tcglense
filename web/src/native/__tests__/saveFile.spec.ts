import { expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  writeFile: vi.fn<(options: object) => Promise<{ uri: string }>>(async () => ({
    uri: 'file:///cache/a.csv',
  })),
  share: vi.fn<(options: object) => Promise<object>>(async () => ({})),
}))
vi.mock('@capacitor/filesystem', () => ({
  Directory: { Cache: 'CACHE' },
  Encoding: { UTF8: 'utf8' },
  Filesystem: { writeFile: mocks.writeFile },
}))
vi.mock('@capacitor/share', () => ({ Share: { share: mocks.share } }))
vi.mock('@/lib/platform', () => ({ isNativeApp: () => true }))

import { downloadBlob } from '@/lib/download'

it('shares an export instead of downloading it, and lets the sheet be closed', async () => {
  // jsdom's Blob has no text().
  const blob = { text: async () => 'Name\nSol Ring' } as Blob
  await downloadBlob(blob, 'a.csv')
  expect(mocks.writeFile).toHaveBeenCalledWith(
    expect.objectContaining({ path: 'a.csv', data: 'Name\nSol Ring' }),
  )
  expect(mocks.share).toHaveBeenCalledWith({ title: 'a.csv', files: ['file:///cache/a.csv'] })

  mocks.share.mockRejectedValueOnce(new Error('Share canceled'))
  await downloadBlob(blob, 'a.csv')
  mocks.share.mockRejectedValueOnce(new Error('no space'))
  await expect(downloadBlob(blob, 'a.csv')).rejects.toThrow('no space')
})
