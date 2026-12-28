// Whisper + Ollama, end to end, on a Mac: Japanese speech in, English captions out, with the
// original and its furigana under them. The speech is a file (`scripts/make-test-audio.sh`) that
// Rehearse plays through the real capture pipeline, so Whisper, Ollama, the core and both
// windows all run for real. Needs Ollama running with a model pulled, and Whisper Small
// installed. Opt-in: `npm run test:e2e:mac`.

import { expect, test } from '@playwright/test';
import { existsSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import {
	AUDIO_DIR,
	type Browser,
	inWindow,
	installedModel,
	launch,
	OUT_DIR,
	resetProfile,
	type Running,
	screenshot
} from './app';

const OLLAMA = 'http://127.0.0.1:11434';

async function ollamaModel(): Promise<string | undefined> {
	try {
		const { models } = (await (await fetch(`${OLLAMA}/api/tags`)).json()) as {
			models: { name: string }[];
		};
		const names = models.map((m) => m.name);
		// A chat model that translates: not a base or coder model, which loop on this prompt.
		const wanted = process.env.OLLAMA_MODEL ?? 'qwen3.5:9b';
		return names.find((n) => n === wanted);
	} catch {
		return undefined;
	}
}

/** What a window shows now, as the test sees it. */
async function overlayState(browser: Browser) {
	await inWindow(browser, 'overlay');
	return browser.execute(() => ({
		text: document.body.innerText,
		originals: [...document.querySelectorAll('.original')].map(
			(el) => el.textContent?.trim() ?? ''
		),
		rubies: [...document.querySelectorAll('.original ruby')].map((el) => el.textContent ?? ''),
		rts: [...document.querySelectorAll('.original rt')].map((el) => el.textContent ?? '')
	}));
}

async function rehearse(browser: Browser, model: string, showOriginal: boolean) {
	await inWindow(browser, 'operator');
	await browser.execute(
		(options, flag) => {
			localStorage.setItem('session.options', JSON.stringify(options));
			localStorage.setItem('overlay.showOriginal', flag);
		},
		{
			source: 'microphone',
			mode: 'translate',
			provider: 'whisper-ollama',
			whisperModel: 'small',
			spokenLanguage: 'ja',
			targetLanguage: 'en',
			ollamaModel: model,
			micDeviceName: null
		},
		String(showOriginal)
	);
	await browser.refresh();
	const button = await browser.$(
		'//button[normalize-space(.)="Rehearse" or .//*[normalize-space(.)="Rehearse"]]'
	);
	await button.waitForClickable({ timeout: 30_000 });
	await button.click();
}

test.describe('Whisper + Ollama', () => {
	let model: string | undefined;
	let app: Running | undefined;
	const wav = path.join(AUDIO_DIR, 'ja.wav');

	test.beforeAll(async () => {
		model = await ollamaModel();
	});

	test.beforeEach(() => {
		test.skip(process.platform !== 'darwin', 'drives the macOS build');
		test.skip(!model, `Ollama is not running at ${OLLAMA}, or has no model`);
		test.skip(!installedModel('ggml-small-q5_1.bin'), 'Whisper Small is not installed');
		test.skip(!existsSync(wav), 'run `bash scripts/make-test-audio.sh` first');
	});

	test.afterEach(async ({}, testInfo) => {
		if (app && testInfo.status !== testInfo.expectedStatus) {
			// What a person would look at first: both windows, the operator's text, the app's log.
			const { browser } = app;
			const tag = testInfo.title.replace(/\W+/g, '-');
			for (const handle of ['operator', 'overlay'] as const) {
				await inWindow(browser, handle).catch(() => undefined);
				await screenshot(browser, `failed-${tag}-${handle}`).catch(() => undefined);
			}
			await inWindow(browser, 'operator').catch(() => undefined);
			const text = await browser.execute(() => document.body.innerText).catch(() => '');
			await testInfo.attach('operator-text', { body: String(text) });
			await testInfo.attach('app-log', { body: app.log() });
			await writeFile(path.join(OUT_DIR, `failed-${tag}.log`), app.log());
			await writeFile(path.join(OUT_DIR, `failed-${tag}.txt`), String(text));
		}
		await app?.stop();
		app = undefined;
	});

	for (const showOriginal of [true, false]) {
		test(`Japanese speech: original ${showOriginal ? 'shown' : 'hidden'}`, async ({}, testInfo) => {
			await resetProfile(['ggml-small-q5_1.bin']);
			app = await launch(wav);
			const { browser } = app;
			await rehearse(browser, model!, showOriginal);

			// An English caption on the overlay, made from Japanese speech by the local model.
			await expect
				.poll(async () => (await overlayState(browser)).text, {
					timeout: 120_000,
					message: 'the overlay shows an English caption'
				})
				.toMatch(/[A-Za-z]{4,}/);
			// Let the whole sentence arrive before judging the second line.
			await new Promise((resolve) => setTimeout(resolve, 8_000));

			const state = await overlayState(browser);
			await screenshot(browser, `overlay-original-${showOriginal}`);
			await inWindow(browser, 'operator');
			await screenshot(browser, `operator-original-${showOriginal}`);
			await testInfo.attach('overlay', { body: JSON.stringify(state, null, 2) });

			if (showOriginal) {
				expect(state.originals.join(' '), 'the overlay shows the Japanese original').toMatch(
					/[\u3040-\u30ff\u4e00-\u9fff]/
				);
				expect(state.rts.length, 'kanji carry furigana').toBeGreaterThan(0);
			} else {
				expect(state.originals, 'no original line when it is off').toEqual([]);
			}
		});
	}
});
