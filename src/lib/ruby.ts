import type { RubySeg } from './types';

const squash = (text: string): string => text.replace(/\s+/g, '');

/** Whether the readings still describe `text`: they are made for the whole original line, so a
 *  line that was cut, or cleaned of words, is shown plain rather than with the wrong readings. */
export function rubyMatches(segments: RubySeg[] | undefined, text: string): boolean {
	return (
		!!segments?.length && squash(segments.map((segment) => segment.base).join('')) === squash(text)
	);
}

/** The runs of a line that may carry readings: what was stored, or nothing. Storage outlives
 *  updates and can hold anything, so a run that is not text is not kept. */
export function readRuby(value: unknown): RubySeg[] | undefined {
	if (!Array.isArray(value)) return undefined;
	const segments: RubySeg[] = [];
	for (const item of value) {
		if (typeof item !== 'object' || item === null) return undefined;
		const { base, reading } = item as Record<string, unknown>;
		if (typeof base !== 'string') return undefined;
		if (reading !== undefined && typeof reading !== 'string') return undefined;
		segments.push(reading ? { base, reading } : { base });
	}
	return segments.length ? segments : undefined;
}

/** The runs of `text`, with the readings it has: `segments` when they describe it, else the text
 *  as one run. For joining lines of which only some have readings. */
export function runsOf(segments: RubySeg[] | undefined, text: string): RubySeg[] {
	return rubyMatches(segments, text) ? segments! : text ? [{ base: text }] : [];
}

/** Two lines' runs as one, with a space between them, as their texts are joined. */
export function joinRuby(first: RubySeg[], second: RubySeg[]): RubySeg[] {
	return [...first, ...(first.length && second.length ? [{ base: ' ' }] : []), ...second];
}

/** How a text format writes a reading: as HTML ruby, which Markdown viewers and WebVTT players
 *  set above the kanji, or in brackets after them, for the formats that have no ruby. */
export type RubyStyle = 'tags' | 'brackets';

/** `segments` as one line of text in `style`, each part passed through `escape` first. */
export function formatRuby(
	segments: RubySeg[],
	style: RubyStyle,
	escape: (text: string) => string = (text) => text
): string {
	return segments
		.map(({ base, reading }) => {
			if (!reading) return escape(base);
			return style === 'tags'
				? `<ruby>${escape(base)}<rp>(</rp><rt>${escape(reading)}</rt><rp>)</rp></ruby>`
				: `${escape(base)}(${escape(reading)})`;
		})
		.join('');
}
