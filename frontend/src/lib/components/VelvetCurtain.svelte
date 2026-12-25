<script lang="ts">
	import { ShieldAlert, AlertTriangle, CheckCircle, X } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';
	import { getContentMode } from '#lib/gatekeeper.svelte';

	const contentModeState = getContentMode();

	let {
		isOpen = $bindable(false),
		onConsent,
		onCancel
	}: {
		isOpen: boolean;
		onConsent?: () => void;
		onCancel?: () => void;
	} = $props();

	function handleConfirm() {
		contentModeState.grantAdultConsent();
		contentModeState.setMode(true);
		isOpen = false;
		if (onConsent) {
			onConsent();
		}
	}

	function handleClose() {
		isOpen = false;
		if (onCancel) {
			onCancel();
		}
	}
</script>

{#if isOpen}
	<div
		class="fixed inset-0 z-50 flex items-center justify-center overflow-y-auto bg-[var(--bg)] p-4 animate-in fade-in-0 duration-150"
		role="dialog"
		aria-modal="true"
		aria-labelledby="consent-title"
	>
		<div
			class="relative my-auto max-h-[90dvh] w-full max-w-lg overflow-y-auto rounded-[6px] border border-slate-border/80 bg-[var(--surface)] p-5 sm:p-8 text-[var(--text)]"
		>
			<!-- Close Icon Button -->
			<button
				type="button"
				class="hover:bg-slate-elevated text-[var(--text-2)] hover:text-soft-ivory absolute top-4 right-4 rounded-[6px] p-2 transition-colors"
				onclick={handleClose}
				aria-label="Close dialog"
			>
				<X class="h-4 w-4" />
			</button>

			<div class="flex flex-col items-center text-center">
				<!-- Warning Badge -->
				<div
					class="mb-4 flex h-16 w-16 items-center justify-center rounded-[6px] bg-amber-500/10 text-amber-400 border border-amber-500/20"
				>
					<ShieldAlert class="h-8 w-8" />
				</div>

				<div class="inline-flex items-center gap-1.5 rounded-[6px] bg-amber-500/15 px-3 py-1 text-xs font-semibold text-amber-400 mb-2">
					<span class="inline-block h-2 w-2 rounded-full bg-amber-400"></span>
					Age-Restricted Content (18+)
				</div>

				<h2 id="consent-title" class="text-xl font-semibold tracking-tight text-[var(--text)] sm:text-2xl">
					Adult Content Consent
				</h2>

				<p class="text-[var(--text-2)] mt-3 text-xs leading-relaxed sm:text-sm">
					This section contains sexually explicit material intended solely for adults aged 18 and older (or legal age of majority in your jurisdiction).
				</p>

				<div class="mt-4 rounded-[6px] border border-slate-border/60 bg-[var(--bg)] p-3.5 text-left text-xs text-[var(--text-2)] space-y-1.5 w-full">
					<div class="flex items-start gap-2">
						<CheckCircle class="h-4 w-4 shrink-0 text-[var(--accent)] mt-0.5" />
						<span>Adult content is kept completely isolated from general feeds and search.</span>
					</div>
					<div class="flex items-start gap-2">
						<CheckCircle class="h-4 w-4 shrink-0 text-[var(--accent)] mt-0.5" />
						<span>You can revoke this consent or return to the safe general feed at any time.</span>
					</div>
				</div>

				<div class="mt-6 flex w-full flex-col-reverse gap-3 sm:flex-row sm:justify-end">
					<Button
						type="button"
						variant="outline"
						class="w-full rounded-[6px] border-[var(--border)] text-[var(--text)] hover:bg-slate-elevated sm:w-auto"
						onclick={handleClose}
					>
						Keep Me Safe (Exit)
					</Button>
					<Button
						type="button"
						class="w-full rounded-[6px] bg-amber-500 hover:bg-amber-400 text-[var(--accent-fg)] shadow-amber-500/20 sm:w-auto font-semibold"
						onclick={handleConfirm}
					>
						I am 18 or Older & Consent
					</Button>
				</div>
			</div>
		</div>
	</div>
{/if}
