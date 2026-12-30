// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { decodeRecovery, encodeRecovery } from './document';
import { formatRuby, joinRuby, readRuby, runsOf } from './ruby';
import { DEFAULT_LABELS, formatTranscript, groupTranscript } from './transcript';
import type { RubySeg, TranscriptLine } from './types';
import { wordDocument } from './wordDocument';

// The original speech with furigana in a saved transcript: ruby tags in Markdown and WebVTT,
// brackets in text and SRT, Word's own phonetic guide in a Word file.

const today: RubySeg[] = [{ base: '今日', reading: 'きょう' }, { base: 'は晴れ' }];
const walk: RubySeg[] = [{ base: '散歩', reading: 'さんぽ' }, { base: 'に行く' }];

function line(id: number, text: string, sourceText: string, sourceRuby?: RubySeg[]) {
	const startMs = id * 1000;
	return {
		id,
		text,
		sourceText,
		...(sourceRuby ? { sourceRuby } : {}),
		origin: 'microphone',
		startMs,
		endMs: startMs + 900
	} satisfies TranscriptLine;
}

const spoken = [line(1, 'It is sunny today.', '今日は晴れ', today)];
const at = new Date('2026-12-30T10:00:00Z');

describe('furigana in an export', () => {
	it('writes ruby tags in Markdown, with the words escaped', () => {
		const markdown = formatTranscript(spoken, 'markdown', at, DEFAULT_LABELS, { original: true });
		expect(markdown).toContain(
			'> *Original:* <ruby>今日<rp>(</rp><rt>きょう</rt><rp>)</rp></ruby>は晴れ'
		);
		const markup = [line(1, 'x', 'a < b', [{ base: 'a < b' }])];
		expect(formatTranscript(markup, 'markdown', at, DEFAULT_LABELS, { original: true })).toContain(
			'a &lt; b'
		);
	});

	it('writes brackets in plain text', () => {
		const text = formatTranscript(spoken, 'text', at, DEFAULT_LABELS, { original: true });
		expect(text).toContain('Original: 今日(きょう)は晴れ');
		expect(text).not.toContain('<ruby>');
	});

	it('writes ruby tags in WebVTT and brackets in SRT', () => {
		const options = { original: true };
		const vtt = formatTranscript(spoken, 'vtt', at, DEFAULT_LABELS, options);
		expect(vtt).toContain('<i><ruby>今日<rp>(</rp><rt>きょう</rt><rp>)</rp></ruby>は晴れ</i>');
		const srt = formatTranscript(spoken, 'srt', at, DEFAULT_LABELS, options);
		expect(srt).toContain('<i>今日(きょう)は晴れ</i>');
	});

	it('writes no original, or a plain one, when readings are not there to write', () => {
		expect(formatTranscript(spoken, 'text', at, DEFAULT_LABELS)).not.toContain('今日');
		const none = [line(1, 'Hello', '今日は晴れ')];
		expect(formatTranscript(none, 'markdown', at, DEFAULT_LABELS, { original: true })).toContain(
			'> *Original:* 今日は晴れ'
		);
	});

	it('leaves out readings that no longer describe the line', () => {
		const cut = [line(1, 'Hello', '今日は', today)];
		const text = formatTranscript(cut, 'text', at, DEFAULT_LABELS, { original: true });
		expect(text).toContain('Original: 今日は');
		expect(text).not.toContain('きょう');
	});

	it('joins the readings of the lines of a paragraph as their words are joined', () => {
		const lines = [
			line(2, 'Let us walk.', '散歩に行く', walk),
			line(1, 'Sunny.', '今日は晴れ', today)
		];
		const [paragraph] = groupTranscript(lines);
		expect(paragraph.sourceText).toBe('今日は晴れ 散歩に行く');
		expect(formatRuby(paragraph.sourceRuby!, 'brackets')).toBe(
			'今日(きょう)は晴れ 散歩(さんぽ)に行く'
		);
	});

	it('keeps a line without readings plain inside a paragraph that has some', () => {
		const lines = [line(2, 'Walk.', '散歩に行く'), line(1, 'Sunny.', '今日は晴れ', today)];
		const [paragraph] = groupTranscript(lines);
		expect(formatRuby(paragraph.sourceRuby!, 'brackets')).toBe('今日(きょう)は晴れ 散歩に行く');
	});
});

describe('furigana in Word', () => {
	it('sets the readings as a phonetic guide above the base', () => {
		const xml = wordDocument(spoken, at, DEFAULT_LABELS, { original: true });
		const document = new DOMParser().parseFromString(xml, 'application/xml');
		expect(document.querySelector('parsererror')).toBeNull();
		const guides = [...document.getElementsByTagName('w:ruby')];
		expect(guides).toHaveLength(1);
		expect(guides[0].getElementsByTagName('w:rt')[0].textContent).toBe('きょう');
		expect(guides[0].getElementsByTagName('w:rubyBase')[0].textContent).toBe('今日');
		expect(xml).toContain('は晴れ');
	});

	it('writes no guide when the original is not asked for', () => {
		expect(wordDocument(spoken, at, DEFAULT_LABELS)).not.toContain('w:ruby');
	});
});

describe('furigana in storage', () => {
	it('survives the recovery file', () => {
		const snapshot = decodeRecovery(encodeRecovery(spoken, at));
		expect(snapshot?.lines[0].sourceRuby).toEqual(today);
	});

	it('drops readings of the wrong shape or for other words', () => {
		const wrong = { ...spoken[0], sourceRuby: [{ base: 3 }] };
		expect(
			decodeRecovery(encodeRecovery([wrong as never], at))?.lines[0].sourceRuby
		).toBeUndefined();
		const other = { ...spoken[0], sourceText: '別の文' };
		expect(decodeRecovery(encodeRecovery([other], at))?.lines[0].sourceRuby).toBeUndefined();
	});
});

describe('the helpers', () => {
	it('reads only well-formed runs', () => {
		expect(readRuby(today)).toEqual(today);
		expect(readRuby('x')).toBeUndefined();
		expect(readRuby([{ base: 'a', reading: 3 }])).toBeUndefined();
		expect(readRuby([])).toBeUndefined();
	});

	it('joins runs with a space, and makes one run of plain text', () => {
		expect(joinRuby([{ base: 'a' }], [{ base: 'b' }])).toEqual([
			{ base: 'a' },
			{ base: ' ' },
			{ base: 'b' }
		]);
		expect(runsOf(undefined, 'abc')).toEqual([{ base: 'abc' }]);
		expect(runsOf(undefined, '')).toEqual([]);
	});
});
