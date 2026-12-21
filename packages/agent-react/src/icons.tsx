/** Feather-geometry icons exactly as drawn in the Wonder "Penguin" Agent panel (24×24, stroke 2, round caps). */
import type { SVGProps } from "react";

const base = { stroke: "currentColor", fill: "none", strokeWidth: 2, viewBox: "0 0 24 24", strokeLinecap: "round", strokeLinejoin: "round", width: "100%", height: "100%", "aria-hidden": true } as const;
type P = SVGProps<SVGSVGElement>;

export const CodeIcon = (p: P) => (<svg {...base} {...p}><polyline points="16 18 22 12 16 6" /><polyline points="8 6 2 12 8 18" /></svg>);
export const ChevronDownIcon = (p: P) => (<svg {...base} {...p}><polyline points="6 9 12 15 18 9" /></svg>);
export const ChevronRightIcon = (p: P) => (<svg {...base} {...p}><polyline points="9 18 15 12 9 6" /></svg>);
export const ChevronsLeftIcon = (p: P) => (<svg {...base} {...p}><polyline points="11 17 6 12 11 7" /><polyline points="18 17 13 12 18 7" /></svg>);
export const ArrowUpIcon = (p: P) => (<svg {...base} {...p}><line x1="12" y1="19" x2="12" y2="5" /><polyline points="5 12 12 5 19 12" /></svg>);
export const AlertTriangleIcon = (p: P) => (<svg {...base} {...p}><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" /><line x1="12" y1="9" x2="12" y2="13" /><line x1="12" y1="17" x2="12.01" y2="17" /></svg>);
export const LayoutIcon = (p: P) => (<svg {...base} {...p}><rect x="3" y="3" width="18" height="18" rx="2" ry="2" /><line x1="3" y1="9" x2="21" y2="9" /><line x1="9" y1="21" x2="9" y2="9" /></svg>);
// Not in the design (no stop/check/plus icons there); same Feather family for consistency.
export const SquareIcon = (p: P) => (<svg {...base} {...p}><rect x="5" y="5" width="14" height="14" rx="2" ry="2" fill="currentColor" stroke="none" /></svg>);
export const CheckIcon = (p: P) => (<svg {...base} {...p}><polyline points="20 6 9 17 4 12" /></svg>);
export const PlusIcon = (p: P) => (<svg {...base} {...p}><line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" /></svg>);
export const RotateIcon = (p: P) => (<svg {...base} {...p}><polyline points="1 4 1 10 7 10" /><path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10" /></svg>);
