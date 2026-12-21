<script lang="ts" module>
	import { type VariantProps, tv } from 'tailwind-variants';
	import { cn, type WithElementRef } from '#lib/utils.js';
	import type { HTMLAnchorAttributes, HTMLButtonAttributes } from 'svelte/elements';

	export const buttonVariants = tv({
		base: "inline-flex shrink-0 items-center justify-center whitespace-nowrap rounded-[6px] border border-transparent text-sm font-medium transition-colors duration-150 outline-none select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)] disabled:pointer-events-none disabled:opacity-45 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4 cursor-pointer",
		variants: {
			variant: {
				default:
					'bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-fg)] hover:bg-[var(--accent-hover)] hover:border-[var(--accent-hover)]',
				outline:
					'border-[var(--border)] bg-[var(--bg)] text-[var(--text)] hover:bg-[var(--surface)] active:bg-[var(--active)]',
				secondary:
					'border-[var(--border)] bg-[var(--surface)] text-[var(--text)] hover:bg-[var(--hover)] active:bg-[var(--active)]',
				ghost:
					'text-[var(--text)] hover:bg-[var(--surface)] active:bg-[var(--active)]',
				destructive:
					'border-[var(--danger)]/40 bg-transparent text-[var(--danger)] hover:bg-[var(--danger)]/10',
				link: 'text-[var(--accent)] underline-offset-4 hover:underline border-transparent'
			},
			size: {
				default: 'h-9 gap-1.5 px-3',
				xs: "h-7 gap-1 px-2 text-xs [&_svg:not([class*='size-'])]:size-3.5",
				sm: "h-8 gap-1.5 px-2.5 text-xs [&_svg:not([class*='size-'])]:size-3.5",
				lg: 'h-10 gap-2 px-4 text-sm',
				icon: 'size-9',
				'icon-xs': "size-7 [&_svg:not([class*='size-'])]:size-3.5",
				'icon-sm': 'size-8',
				'icon-lg': 'size-10'
			}
		},
		defaultVariants: {
			variant: 'default',
			size: 'default'
		}
	});

	export type ButtonVariant = VariantProps<typeof buttonVariants>['variant'];
	export type ButtonSize = VariantProps<typeof buttonVariants>['size'];

	export type ButtonProps = WithElementRef<HTMLButtonAttributes> &
		WithElementRef<HTMLAnchorAttributes> & {
			variant?: ButtonVariant;
			size?: ButtonSize;
		};
</script>

<script lang="ts">
	let {
		class: className,
		variant = 'default',
		size = 'default',
		ref = $bindable(null),
		href = undefined,
		type = 'button',
		disabled,
		children,
		...restProps
	}: ButtonProps = $props();
</script>

{#if href}
	<a
		bind:this={ref}
		data-slot="button"
		class={cn(buttonVariants({ variant, size }), className)}
		href={disabled ? undefined : href}
		aria-disabled={disabled}
		role={disabled ? 'link' : undefined}
		tabindex={disabled ? -1 : undefined}
		{...restProps}
	>
		{@render children?.()}
	</a>
{:else}
	<button
		bind:this={ref}
		data-slot="button"
		class={cn(buttonVariants({ variant, size }), className)}
		{type}
		{disabled}
		{...restProps}
	>
		{@render children?.()}
	</button>
{/if}
