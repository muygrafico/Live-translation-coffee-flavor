<script lang="ts">
	import type { RubySeg } from './types';

	/** Japanese with furigana: each run that holds kanji carries its reading above it. */
	let { segments }: { segments: RubySeg[] } = $props();
</script>

<!-- prettier-ignore -->
<span class="ruby-text">{#each segments as segment, i (i)}{#if segment.reading}<ruby>{segment.base}<rp>(</rp><rt>{segment.reading}</rt><rp>)</rp></ruby>{:else}{segment.base}{/if}{/each}</span>

<style>
	.ruby-text {
		line-height: 1.95;
	}
	ruby {
		ruby-position: over;
	}
	rt {
		font-weight: 500;
	}
</style>
