/**
 * Runs in the page's own world, only on the sites whose spec asks for it
 * (`codeBlock.redrawn.fromPage`), beside the content script. Answers with the
 * exact code of a code box; see `src/shared/page-code.ts`. The sites are named
 * here one by one, so nothing about the others is in the page's world.
 */
import { answerForCode } from '../shared/page-code.ts';
import { qwenProvider } from '../providers/qwen.ts';

if (qwenProvider.origins.includes(location.origin) && qwenProvider.codeBlock !== undefined) answerForCode(document, qwenProvider.codeBlock.block);
