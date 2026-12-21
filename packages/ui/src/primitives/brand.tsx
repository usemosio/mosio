/** The Mosio logo (mark + wordmark). The wordmark takes `currentColor`, so it reads on both themes. */
import { useId } from "react";

export function MosioLogo({ className, testId, markOnly }: { className?: string; testId?: string; markOnly?: boolean }) {
  const id = useId().replace(/:/g, "");
  const back = `mosio-back-${id}`;
  const front = `mosio-front-${id}`;
  return (
    <svg xmlns="http://www.w3.org/2000/svg" viewBox={markOnly ? "0 0 315 315" : "0 0 1050 315"} role="img" aria-label="Mosio" className={className} data-testid={testId}>
      <defs>
        <linearGradient id={back} x1="0" y1="0" x2="1" y2="1">
          <stop stopColor="#81D4FF" />
          <stop offset="1" stopColor="#57AEF6" />
        </linearGradient>
        <linearGradient id={front} x1=".12" y1=".05" x2=".9" y2="1">
          <stop stopColor="#2251FF" />
          <stop offset="1" stopColor="#3577FF" />
        </linearGradient>
      </defs>
      <g transform="translate(8 9) scale(3.72)">
        <path d="M4 27C4 23 6 20 10 18L39 5C44 3 49 6 49 12V44C49 48 46 51 42 53L13 65C8 67 4 64 4 59V27Z" fill={`url(#${back})`} />
        <path d="M27 35C27 31 29 28 33 26L62 13C67 11 72 14 72 20V52C72 56 69 59 65 61L36 73C31 75 27 72 27 67V35Z" fill={`url(#${front})`} />
      </g>
      <g fill="currentColor" transform="translate(322 262) scale(0.105469 -0.105469)">
        <path d="M86 0H486V606C486 702 538 762 619 762C702 762 754 702 754 606V0H1134V606C1134 702 1186 762 1266 762C1349 762 1402 702 1402 606V0H1802V706C1802 933 1656 1080 1444 1080C1295 1080 1155 1007 1102 860C1060 1008 935 1080 796 1080C656 1080 529 1008 470 849V1056H86Z" />
        <path d="M622 -24C966 -24 1198 190 1198 528C1198 865 966 1080 622 1080C279 1080 46 865 46 528C46 189 279 -24 622 -24ZM622 288C527 288 450 369 450 528C450 687 527 768 622 768C717 768 794 687 794 528C794 369 717 288 622 288Z" transform="translate(1857 0)" />
        <path d="M584 -27C900 -27 1108 129 1108 353C1108 511 1004 602 782 639L556 677C493 688 458 712 458 745C458 784 501 813 578 813C655 813 714 766 716 705H1080C1074 934 881 1077 562 1077C246 1077 60 941 60 723C60 552 174 443 386 409L584 377C664 364 702 341 702 307C702 266 657 239 578 239C492 239 439 282 430 345H36C57 122 270 -27 584 -27Z" transform="translate(3070 0)" />
        <path d="M86 0H486V1056H86ZM285 1126C410 1126 498 1206 498 1319C498 1431 410 1510 285 1510C160 1510 72 1431 72 1319C72 1206 160 1126 285 1126Z" transform="translate(4183 0)" />
        <path d="M622 -24C966 -24 1198 190 1198 528C1198 865 966 1080 622 1080C279 1080 46 865 46 528C46 189 279 -24 622 -24ZM622 288C527 288 450 369 450 528C450 687 527 768 622 768C717 768 794 687 794 528C794 369 717 288 622 288Z" transform="translate(4724 0)" />
      </g>
    </svg>
  );
}
