import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { get } from 'svelte/store';
import OllamaModelSelect from './OllamaModelSelect.svelte';
import { en } from './i18n/en';
import { setLocale } from './i18n';
import { DEFAULT_START_OPTIONS } from './startOptions';
import { options } from './stores';
import type { StartOptions } from './types';

const mocks = vi.hoisted(() => ({ models: vi.fn() }));
vi.mock('./tauri', () => ({
	isTauri: () => true,
	api: { ollamaModels: mocks.models }
}));

function mount(setup: Partial<StartOptions> = {}, locked = false) {
	options.set({
		...DEFAULT_START_OPTIONS,
		mode: 'translate',
		provider: 'whisper-ollama',
		...setup
	});
	return render(OllamaModelSelect, { locked });
}

const offered = (select: HTMLElement) =>
	[...(select as HTMLSelectElement).options].map((option) => option.text);

beforeEach(() => {
	cleanup();
	setLocale('en');
	mocks.models.mockReset().mockResolvedValue({ running: true, models: [] });
});

describe('choosing the Ollama model', () => {
	it('lists what is installed and chooses the default when none is chosen yet', async () => {
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b', 'qwen2.5:3b'] });
		const view = mount();
		const select = view.getByRole('combobox', { name: en.whisper.ollamaModel });
		await waitFor(() => expect(offered(select)).toEqual(['gemma3:4b', 'qwen2.5:3b']));
		await waitFor(() => expect(get(options).ollamaModel).toBe('qwen2.5:3b'));
		expect((select as HTMLSelectElement).value).toBe('qwen2.5:3b');
	});

	it('takes the first model when the default is not installed', async () => {
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b', 'llama3.2:3b'] });
		mount();
		await waitFor(() => expect(get(options).ollamaModel).toBe('gemma3:4b'));
	});

	it('keeps a saved model that is installed, and replaces one that is gone', async () => {
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b', 'qwen2.5:3b'] });
		mount({ ollamaModel: 'gemma3:4b' });
		await waitFor(() => expect(mocks.models).toHaveBeenCalled());
		await Promise.resolve();
		expect(get(options).ollamaModel).toBe('gemma3:4b');

		cleanup();
		mount({ ollamaModel: 'removed:1b' });
		await waitFor(() => expect(get(options).ollamaModel).toBe('qwen2.5:3b'));
	});

	it('puts the operator’s choice in the setup', async () => {
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b', 'qwen2.5:3b'] });
		const view = mount();
		const select = view.getByRole('combobox', { name: en.whisper.ollamaModel });
		await waitFor(() => expect(offered(select)).toHaveLength(2));
		await fireEvent.change(select, { target: { value: 'gemma3:4b' } });
		expect(get(options).ollamaModel).toBe('gemma3:4b');
	});

	it('says when Ollama is not running, and leaves the setup as it was', async () => {
		mocks.models.mockResolvedValue({ running: false, models: [] });
		const view = mount({ ollamaModel: 'qwen2.5:3b' });
		await waitFor(() => view.getByText(en.whisper.ollamaOffline));
		expect(view.getByRole('combobox', { name: en.whisper.ollamaModel })).toBeDisabled();
		expect(get(options).ollamaModel).toBe('qwen2.5:3b');
	});

	it('says when Ollama has no model that can translate', async () => {
		mocks.models.mockResolvedValue({ running: true, models: [] });
		const view = mount();
		await waitFor(() => view.getByText(en.whisper.ollamaNone));
		expect(get(options).ollamaModel).toBeUndefined();
	});

	it('reads the list again on Refresh, and picks up a model installed meanwhile', async () => {
		mocks.models.mockResolvedValueOnce({ running: false, models: [] });
		const view = mount();
		await waitFor(() => view.getByText(en.whisper.ollamaOffline));
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b'] });
		await fireEvent.click(view.getByRole('button', { name: en.history.refresh }));
		await waitFor(() => expect(get(options).ollamaModel).toBe('gemma3:4b'));
		expect(view.queryByText(en.whisper.ollamaOffline)).toBeNull();
	});

	it('changes nothing while a session is running', async () => {
		mocks.models.mockResolvedValue({ running: true, models: ['gemma3:4b'] });
		const view = mount({ ollamaModel: 'removed:1b' }, true);
		const select = view.getByRole('combobox', { name: en.whisper.ollamaModel });
		await waitFor(() => expect(offered(select)).toEqual(['gemma3:4b']));
		expect(select).toBeDisabled();
		expect(get(options).ollamaModel).toBe('removed:1b');
	});
});
