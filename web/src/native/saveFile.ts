import { Directory, Encoding, Filesystem } from '@capacitor/filesystem'
import { Share } from '@capacitor/share'

/**
 * Hand an exported text file to the system share sheet ("Save to Files", mail, …): a webview
 * has no downloads. The copy sits in the app's cache, which the OS clears when it needs room.
 */
export async function shareTextFile(blob: Blob, filename: string): Promise<void> {
  const { uri } = await Filesystem.writeFile({
    path: filename,
    data: await blob.text(),
    directory: Directory.Cache,
    encoding: Encoding.UTF8,
  })
  try {
    await Share.share({ title: filename, files: [uri] })
  } catch (error) {
    // Closing the sheet rejects too, and is not a failure.
    if (!/cancel/i.test(error instanceof Error ? error.message : String(error))) throw error
  }
}
