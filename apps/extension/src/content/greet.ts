/**
 * What a new connection to the background is told first: the page, and then
 * what a background that started again would not know otherwise.
 */
import type { ContentToBg } from '../shared/internal.ts';

export function greet(port: { postMessage(m: ContentToBg): void }, hello: ContentToBg, pageFileWaiting: boolean): void {
  port.postMessage(hello);
  // The background starts every page as new: a waiting page file is told again.
  if (pageFileWaiting) port.postMessage({ k: 'page_file', waiting: true });
}
