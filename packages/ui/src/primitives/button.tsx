/**
 * Button (Wonder `Action/Button`) on Base UI. Tones follow the Wonder main: primary (accent, 600), outline / strong /
 * amber (500, text-primary), ghost (400, text-secondary). Sizes are the Wonder control heights: xs 24, sm 28, md 30,
 * lg 32 (13 px), xl 36 (13 px). `icon`, `icon-sm` and `play` are the square/round Player transport shapes, and
 * `active` is the pressed ghost state; hover, focus and disabled states are code-side (Wonder draws none).
 */
import { Button as BaseButton } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "../cn.ts";

export const buttonVariants = cva(
  "inline-flex shrink-0 items-center justify-center gap-1.5 whitespace-nowrap font-sans outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:pointer-events-none disabled:opacity-(--opacity-disabled) data-[disabled]:pointer-events-none data-[disabled]:opacity-(--opacity-disabled) [&_svg]:shrink-0",
  {
    variants: {
      variant: {
        primary: "bg-accent-blue font-semibold text-text-on-accent hover:bg-accent-blue/90",
        outline: "border border-border-strong font-medium text-text-primary hover:bg-surface-hover",
        strong: "border border-border-strong bg-surface-card font-medium text-text-primary hover:bg-surface-hover",
        ghost: "font-normal text-text-secondary hover:bg-surface-hover hover:text-text-primary",
        active: "bg-surface-hover font-medium text-text-primary",
        amber: "border border-accent-amber-edge bg-accent-amber-glow font-medium text-text-primary hover:bg-accent-amber-glow-strong",
        danger: "border border-status-error-glow bg-status-error-glow font-medium text-status-error hover:bg-status-error-glow/80",
        play: "rounded-lg bg-surface-hover text-text-primary hover:bg-border-strong",
      },
      size: {
        xs: "h-(--control-2xs) rounded-md px-2 text-xs",
        sm: "h-(--control-sm) rounded-lg px-2.5 text-xs",
        md: "h-(--control-md) rounded-lg px-3 text-xs",
        lg: "h-(--control-lg) rounded-lg px-3.5 text-[13px]",
        xl: "h-(--control-xl) rounded-lg px-3.5 text-[13px]",
        icon: "size-(--control-lg) rounded-lg",
        "icon-sm": "size-(--control-md) rounded-md",
        play: "mx-1 size-10",
      },
    },
    defaultVariants: { variant: "ghost", size: "sm" },
  },
);

export type ButtonProps = ComponentProps<typeof BaseButton> & VariantProps<typeof buttonVariants>;

export function Button({ className, variant, size, ...props }: ButtonProps) {
  return <BaseButton data-slot="button" className={cn(buttonVariants({ variant, size }), className)} {...props} />;
}
