import { ref } from 'vue';
import { getProxyPort, buildProxyUrl } from '@/services/api';

const proxyPort = ref<number | null>(null);

getProxyPort().then(p => { proxyPort.value = p; });

/**
 * Provides a function to route image URLs through the local MediaProxy,
 * which adds proper Referer/User-Agent headers to bypass hotlink protection.
 */
export function useImageProxy() {
  function proxyImage(url: string | undefined, sourceId: string): string | undefined {
    if (!url || proxyPort.value === null) return url;
    if (url.startsWith('data:') || url.startsWith('blob:')) return url;
    return buildProxyUrl(url, sourceId, proxyPort.value);
  }

  return { proxyImage, proxyPort };
}
