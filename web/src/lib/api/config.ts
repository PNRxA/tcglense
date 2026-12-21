import { request } from './client'
import { setPublicSiteUrl } from '@/lib/siteUrl'
import type { PublicConfig } from './generated'

export type { PublicConfig } from './generated'

/**
 * Public, unauthenticated runtime config the SPA needs before it can render the
 * auth forms (currently the Cloudflare Turnstile site key). Fetched at runtime so
 * the shipped bundle needs no rebuild to change it. No token — a plain public GET.
 *
 * Every read also hands the site's public origin to `lib/siteUrl`, so whichever of the two
 * config readers (`usePublicConfigQuery`, `publicConfig()`) answers first, links follow it.
 */
export async function getConfig(): Promise<PublicConfig> {
  const config = await request<PublicConfig>('/api/config', { cache: 'no-store' })
  setPublicSiteUrl(config.public_site_url)
  return config
}
