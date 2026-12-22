/**
 * Runs in the page's own world, only on the sites whose spec asks for it
 * (`codeBlock.redrawn.fromPage`), beside the content script. Answers with the
 * exact code of a code box; see `src/shared/page-code.ts`.
 */
import { answerForCode } from '../shared/page-code.ts';
import { PROVIDERS } from '#providers';
import { providerForOrigin } from '../providers/spec.ts';

const block = providerForOrigin(PROVIDERS, location.origin)?.codeBlock;
if (block?.redrawn?.fromPage === true) answerForCode(document, block.block);
