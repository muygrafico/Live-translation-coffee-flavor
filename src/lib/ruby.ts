import type { RubySeg } from './types';

const squash = (text: string): string => text.replace(/\s+/g, '');

/** Whether the readings still describe `text`: they are made for the whole original line, so a
 *  line that was cut, or cleaned of words, is shown plain rather than with the wrong readings. */
export function rubyMatches(segments: RubySeg[] | undefined, text: string): boolean {
	return (
		!!segments?.length && squash(segments.map((segment) => segment.base).join('')) === squash(text)
	);
}
