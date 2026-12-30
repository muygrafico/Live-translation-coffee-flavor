// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Provider } from './types';

/** The original speech in a saved transcript: off, except where the engine's point is two
 *  languages, until the operator chooses. Fresh modules each time: the choice is remembered
 *  in memory as well as in storage. */
async function load(provider: Provider) {
	const [{ exportOriginal, options }, { DEFAULT_START_OPTIONS }, { readStored }] =
		await Promise.all([import('./stores'), import('./startOptions'), import('./persisted')]);
	options.set({ ...DEFAULT_START_OPTIONS, provider });
	return { exportOriginal, options, DEFAULT_START_OPTIONS, readStored };
}

describe('the original speech in a transcript', () => {
	beforeEach(() => {
		vi.resetModules();
		localStorage.clear();
	});

	it('is off by default with other engines', async () => {
		const { exportOriginal } = await load('whisper');
		expect(get(exportOriginal)).toBe(false);
	});

	it('is on with Whisper + Ollama before the operator chooses', async () => {
		const { exportOriginal, readStored } = await load('whisper-ollama');
		// A stored `false` is only the default written back, not a choice.
		expect(readStored('transcript.includeOriginal')).toBe('false');
		expect(get(exportOriginal)).toBe(true);
	});

	it('stays off with Whisper + Ollama once the operator turns it off', async () => {
		const { exportOriginal, readStored } = await load('whisper-ollama');
		exportOriginal.set(false);
		expect(get(exportOriginal)).toBe(false);
		expect(readStored('transcript.originalChosen')).toBe('true');
	});

	it('stays on with every engine once the operator turns it on', async () => {
		const { exportOriginal, options, DEFAULT_START_OPTIONS } = await load('whisper');
		exportOriginal.set(true);
		options.set({ ...DEFAULT_START_OPTIONS, provider: 'whisper-ollama' });
		expect(get(exportOriginal)).toBe(true);
	});

	it('keeps an operator choice made in an earlier run', async () => {
		localStorage.setItem('transcript.includeOriginal', 'false');
		localStorage.setItem('transcript.originalChosen', 'true');
		const { exportOriginal } = await load('whisper-ollama');
		expect(get(exportOriginal)).toBe(false);
	});
});
