<script lang="ts">
	import { onMount } from 'svelte';
	import Select from './ui/Select.svelte';
	import ToolButton from './ui/ToolButton.svelte';
	import { t } from './i18n';
	import { OLLAMA_DEFAULT_MODEL } from './providers';
	import { options } from './stores';
	import { api, isTauri } from './tauri';

	/** The model that translates for Whisper + Ollama, chosen from the ones Ollama has installed
	 *  and can write text with. */
	let { locked = false }: { locked?: boolean } = $props();

	let loaded = $state(false);
	let running = $state(true);
	let models = $state<string[]>([]);
	let busy = $state(false);

	async function refresh() {
		if (!isTauri()) return;
		busy = true;
		try {
			const answer = await api.ollamaModels();
			running = answer.running;
			models = answer.models;
		} catch {
			running = false;
			models = [];
		} finally {
			loaded = true;
			busy = false;
		}
	}
	onMount(refresh);

	// A model that is not installed any more, or none chosen yet, gives way to the default when
	// Ollama has it and to the first it has otherwise: Start would only refuse the other.
	$effect(() => {
		if (!models.length || locked) return;
		const chosen = $options.ollamaModel;
		if (chosen && models.includes(chosen)) return;
		const pick = models.includes(OLLAMA_DEFAULT_MODEL) ? OLLAMA_DEFAULT_MODEL : models[0];
		$options = { ...$options, ollamaModel: pick };
	});
</script>

<div class="ollama-model">
	<span class="hint">{$t.whisper.ollamaModel}</span>
	<div class="row">
		<Select
			value={$options.ollamaModel ?? ''}
			disabled={locked || !models.length}
			aria-label={$t.whisper.ollamaModel}
			onchange={(event) => ($options = { ...$options, ollamaModel: event.currentTarget.value })}
		>
			{#if !models.length}<option value="">{OLLAMA_DEFAULT_MODEL}</option>{/if}
			{#each models as model (model)}<option value={model}>{model}</option>{/each}
		</Select>
		<ToolButton size="sm" disabled={locked || busy} onclick={refresh}>
			{$t.history.refresh}
		</ToolButton>
	</div>
	<span class="hint">
		{#if loaded && !running}{$t.whisper.ollamaOffline}{:else if loaded && !models.length}{$t.whisper
				.ollamaNone}{:else}{$t.whisper.ollamaNote}{/if}
	</span>
</div>

<style>
	.ollama-model {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.row :global(.ui-select) {
		flex: 1 1 auto;
		min-width: 0;
	}
</style>
