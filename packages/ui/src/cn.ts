import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

/** The one class-name merger (clsx + tailwind-merge) for every Mosio package. */
export const cn = (...v: ClassValue[]) => twMerge(clsx(v));
