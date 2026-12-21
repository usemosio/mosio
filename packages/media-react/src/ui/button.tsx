// Same variants and API as @mosio/player-react's Button, on Base UI. Replace with an import
// from @mosio/player-react when the workspaces are merged (docs/media/INTEGRATION.md).
import { Button as BaseButton } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "../lib/cn.ts";

export const buttonVariants = cva(
  "inline-flex shrink-0 items-center justify-center gap-1.5 whitespace-nowrap font-sans text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:pointer-events-none disabled:opacity-40 [&_svg]:shrink-0",
  {
    variants: {
      variant: {
        ghost: "text-text-secondary hover:bg-surface-hover hover:text-text-primary",
        outline: "border border-border-default text-text-secondary hover:bg-surface-hover hover:text-text-primary",
        strong: "border border-border-strong bg-surface-card font-medium text-text-primary hover:bg-surface-hover",
        active: "bg-surface-hover text-text-primary",
        primary: "bg-accent-blue font-medium text-text-on-accent hover:bg-accent-blue/90",
        amber: "border border-accent-amber-edge bg-accent-amber-glow font-medium text-text-primary hover:bg-accent-amber-glow-strong",
      },
      size: {
        icon: "size-8 rounded-lg",
        "icon-sm": "size-7 rounded-md",
        sm: "h-7 rounded-lg px-2.5",
        md: "h-[34px] rounded-lg px-3 text-[13px]",
        xs: "h-7 rounded-md px-2",
      },
    },
    defaultVariants: { variant: "ghost", size: "sm" },
  },
);

export type ButtonProps = ComponentProps<typeof BaseButton> & VariantProps<typeof buttonVariants>;

export function Button({ className, variant, size, ...props }: ButtonProps) {
  return <BaseButton data-slot="button" className={cn(buttonVariants({ variant, size }), className)} {...props} />;
}
