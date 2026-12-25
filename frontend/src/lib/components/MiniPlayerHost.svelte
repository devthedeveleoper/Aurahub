<script lang="ts">
	import { Maximize2, X } from 'lucide-svelte';
	import { getMiniPlayer } from '#lib/player.svelte';

	const player = getMiniPlayer();

	let rect = $state<{ top: number; left: number; width: number; height: number } | null>(null);

	function measure() {
		const el = player.slotEl;
		if (!el || player.docked) {
			rect = null;
			return;
		}
		const r = el.getBoundingClientRect();
		rect = {
			top: r.top,
			left: r.left,
			width: r.width,
			height: r.height
		};
	}

	$effect(() => {
		const el = player.slotEl;
		const isDocked = player.docked;
		if (!el || isDocked || typeof window === 'undefined') {
			rect = null;
			return;
		}

		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		window.addEventListener('scroll', measure, { passive: true });
		window.addEventListener('resize', measure, { passive: true });

		return () => {
			observer.disconnect();
			window.removeEventListener('scroll', measure);
			window.removeEventListener('resize', measure);
		};
	});

	let isDockedView = $derived(player.docked || !rect || !player.slotEl);
	let watchHref = $derived(
		player.track
			? `/watch/${player.track.videoId}${player.track.playlistId ? `?list=${encodeURIComponent(player.track.playlistId)}` : ''}`
			: '/'
	);
</script>

{#if player.track}
	<!-- Single persistent iframe container: never reparented so Streamtape playback continues across navigation -->
	<div
		class={isDockedView
			? 'fixed right-3 bottom-16 z-40 w-[min(280px,calc(100vw-1.5rem))] overflow-hidden rounded-[6px] border border-[var(--border)] bg-[var(--surface)] [view-transition-name:mini-player] sm:w-[340px] md:bottom-4'
			: 'fixed z-20 overflow-hidden rounded-[6px] bg-[#0a0b0d] [view-transition-name:mini-player]'}
		style={!isDockedView && rect
			? `top: ${rect.top}px; left: ${rect.left}px; width: ${rect.width}px; height: ${rect.height}px;`
			: undefined}
	>
		{#if isDockedView}
			<div class="flex h-8 items-center gap-2 border-b border-[var(--border)] bg-[var(--bg)] px-2.5">
				<a
					href={watchHref}
					class="min-w-0 flex-1 truncate text-xs font-medium text-[var(--text)] hover:text-[var(--accent)]"
					title={player.track.title}
				>
					{player.track.title}
				</a>
				<a
					href={watchHref}
					class="flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] text-[var(--text-2)] hover:bg-[var(--surface)] hover:text-[var(--text)]"
					title="Back to watch page"
					aria-label="Expand mini player"
				>
					<Maximize2 class="h-3.5 w-3.5" />
				</a>
				<button
					type="button"
					onclick={() => player.close()}
					class="flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text-2)] hover:bg-[var(--surface)] hover:text-[var(--text)]"
					title="Close mini player"
					aria-label="Close mini player"
				>
					<X class="h-3.5 w-3.5" />
				</button>
			</div>
		{/if}

		<div class={isDockedView ? 'aspect-video w-full bg-[#0a0b0d]' : 'h-full w-full bg-[#0a0b0d]'}>
			<iframe
				src={player.track.embedUrl}
				class="h-full w-full border-0"
				allowfullscreen
				allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
				title={player.track.title || 'Video player'}
			></iframe>
		</div>
	</div>
{/if}
