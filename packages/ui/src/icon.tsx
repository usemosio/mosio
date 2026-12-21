import type { ReactNode, SVGProps } from "react";

export type IconProps = SVGProps<SVGSVGElement> & { size?: number | string };
export type IconComponent = ((props: IconProps) => ReactNode) & { displayName: string };

/** Feather-style icon component: 24-unit grid, stroke 2, currentColor. Decorative unless given an aria-label. */
export function createIcon(name: string, children: ReactNode): IconComponent {
  const Icon = ({ size = 16, ...props }: IconProps) => (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={props["aria-label"] ? undefined : true}
      focusable="false"
      data-icon={name}
      {...props}
    >
      {children}
    </svg>
  );
  Icon.displayName = name;
  return Icon;
}
