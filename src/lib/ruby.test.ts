import { describe, expect, it } from 'vitest';
import { rubyMatches } from './ruby';

const runs = [
	{ base: '今日', reading: 'きょう' },
	{ base: 'は' },
	{ base: '晴れ', reading: 'はれ' }
];

describe('rubyMatches', () => {
	it('accepts readings made for exactly this line', () => {
		expect(rubyMatches(runs, '今日は晴れ')).toBe(true);
		expect(rubyMatches(runs, ' 今日は 晴れ ')).toBe(true);
	});

	it('refuses readings for a line that was cut or changed, and for none', () => {
		expect(rubyMatches(runs, 'は晴れ')).toBe(false);
		expect(rubyMatches([], '今日')).toBe(false);
		expect(rubyMatches(undefined, '今日')).toBe(false);
	});
});
