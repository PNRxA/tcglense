import { Browser } from '@capacitor/browser'

/** Open a web page in the system browser's own sheet (SFSafariViewController / Custom Tab). */
export async function openInBrowser(url: string): Promise<void> {
  await Browser.open({ url })
}

/** Put that sheet away; harmless when none is open. */
export async function closeBrowser(): Promise<void> {
  await Browser.close().catch(() => undefined)
}
