// Starts the e2e build of the app on macOS and drives its real windows over WebDriver.
//
// The Windows suite (`e2e/native`) attaches to WebView2 over the DevTools protocol; WKWebView has
// none, so a build with the `e2e` cargo feature embeds a W3C WebDriver server instead
// (`tauri-plugin-webdriver`), and `LIVE_TRANSLATION_TEST_AUDIO` names the WAV that Rehearse plays
// in place of the bundled recording. The app is the same code, window for window.

import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { copyFile, mkdir, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import path from 'node:path';
import { remote } from 'webdriverio';
import { IDENTIFIER, ROOT } from '../native/identity';

export type Browser = Awaited<ReturnType<typeof remote>>;

const PORT = 4445;
export const AUDIO_DIR = path.join(ROOT, 'e2e', 'mac', 'audio');
export const OUT_DIR = path.join(ROOT, 'test-results', 'mac');

/** Where `tauri build --debug` puts the app. */
function appExe(): string {
	const target = process.env.CARGO_TARGET_DIR
		? path.resolve(ROOT, 'src-tauri', process.env.CARGO_TARGET_DIR)
		: path.join(ROOT, 'src-tauri', 'target');
	return path.join(target, 'debug', 'live-translation');
}

/** The folders the e2e identifier owns: its models, its settings, and WebKit's storage. */
function profileDirs(): string[] {
	const library = path.join(homedir(), 'Library');
	return [
		path.join(library, 'Application Support', IDENTIFIER),
		path.join(library, 'WebKit', IDENTIFIER),
		path.join(library, 'Caches', IDENTIFIER)
	];
}

const modelsDir = () => path.join(profileDirs()[0], 'whisper-models');

/** The shipped app's models, which a test borrows rather than downloads. */
export function installedModel(file: string): string | undefined {
	const source = path.join(
		homedir(),
		'Library',
		'Application Support',
		'io.github.fmadore.live-translation',
		'whisper-models',
		file
	);
	return existsSync(source) ? source : undefined;
}

/** Empty the e2e profile, then give it the models the test needs. Never touches another
 *  identifier: the guard in `identity.ts` already refuses one that is not `.e2e`. */
export async function resetProfile(models: string[]): Promise<void> {
	for (const dir of profileDirs()) {
		if (!dir.endsWith('.e2e')) throw new Error(`refusing to delete ${dir}`);
		await rm(dir, { recursive: true, force: true });
	}
	await mkdir(modelsDir(), { recursive: true });
	for (const file of models) {
		const source = installedModel(file);
		if (!source) throw new Error(`${file} is not installed: download it in the app first`);
		await copyFile(source, path.join(modelsDir(), file));
	}
}

export interface Running {
	browser: Browser;
	log: () => string;
	stop: () => Promise<void>;
}

function stopStrays(exe: string): void {
	try {
		execFileSync('pkill', ['-f', exe]);
	} catch {
		// pkill exits 1 when nothing matched.
	}
}

export async function launch(audio: string): Promise<Running> {
	const exe = appExe();
	if (!existsSync(exe)) throw new Error(`${exe} is missing: run \`npm run test:e2e:mac:build\``);
	stopStrays(exe);
	let output = '';
	const child: ChildProcess = spawn(exe, [], {
		env: {
			...process.env,
			TAURI_WEBDRIVER_PORT: String(PORT),
			LIVE_TRANSLATION_TEST_AUDIO: audio
		},
		stdio: ['ignore', 'pipe', 'pipe']
	});
	for (const stream of [child.stdout, child.stderr]) {
		stream?.on('data', (chunk: Buffer) => (output += chunk.toString()));
	}

	const deadline = Date.now() + 60_000;
	for (;;) {
		try {
			const response = await fetch(`http://127.0.0.1:${PORT}/status`);
			if (response.ok) break;
		} catch {
			// not listening yet
		}
		if (child.exitCode !== null) throw new Error(`the app exited early:\n${output}`);
		if (Date.now() > deadline) throw new Error(`WebDriver never came up:\n${output}`);
		await new Promise((resolve) => setTimeout(resolve, 250));
	}

	const browser = await remote({
		hostname: '127.0.0.1',
		port: PORT,
		path: '/',
		capabilities: {},
		logLevel: 'error'
	});
	return {
		browser,
		log: () => output,
		async stop() {
			await browser.deleteSession().catch(() => undefined);
			child.kill('SIGTERM');
			await new Promise((resolve) => setTimeout(resolve, 500));
			if (child.exitCode === null) child.kill('SIGKILL');
		}
	};
}

/** Work in one window: `operator` or `overlay`. */
export async function inWindow(browser: Browser, handle: 'operator' | 'overlay'): Promise<void> {
	await browser.switchToWindow(handle);
}

export async function screenshot(browser: Browser, name: string): Promise<void> {
	await mkdir(OUT_DIR, { recursive: true });
	await writeFile(path.join(OUT_DIR, `${name}.png`), await browser.takeScreenshot(), 'base64');
}
