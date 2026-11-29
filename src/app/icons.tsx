import type { ReactNode } from "react";
import type { Outcome } from "./format.ts";

type ConnectionStatus = "active" | "expired" | "revoked";

const Glyph = ({ children, size = 22 }: { children: ReactNode; size?: number }) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.75"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    {children}
  </svg>
);

type IconProps = { size?: number };

export const InboxIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M3 13h4.5l1.5 3h6l1.5-3H21" />
    <path d="M5.6 5h12.8L21 13v4.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5V13z" />
  </Glyph>
);

export const LinkIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M10.5 13.5a4 4 0 0 0 5.66 0l2.84-2.84a4 4 0 0 0-5.66-5.66l-1 1" />
    <path d="M13.5 10.5a4 4 0 0 0-5.66 0L5 13.34A4 4 0 0 0 10.66 19l1-1" />
  </Glyph>
);

export const SlidersIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M4 8h9M19 8h1M4 16h1M11 16h9" />
    <circle cx="16" cy="8" r="2.5" />
    <circle cx="8" cy="16" r="2.5" />
  </Glyph>
);

export const ArrowLeftIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M19 12H5M11 6l-6 6 6 6" />
  </Glyph>
);

export const CloseIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />
  </Glyph>
);

export const CheckIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M5 12.5l4.5 4.5L19 7.5" />
  </Glyph>
);

export const ChevronIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M9.5 6l6 6-6 6" />
  </Glyph>
);

export const ChevronDownIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M6 9.5l6 6 6-6" />
  </Glyph>
);

export const FilterIcon = (props: IconProps) => (
  <Glyph {...props}>
    <path d="M4 7h16M7 12h10M10 17h4" />
  </Glyph>
);

const OUTCOME_PATH: Record<Outcome, ReactNode> = {
  succeeded: <path d="M7 12.5l3.2 3.2L17 9" />,
  denied: <path d="M7.5 12h9" />,
  failed: <path d="M12 6.8v6.4M12 16.8v.2" />,
  unfinished: <path d="M7 12h.01M12 12h.01M17 12h.01" />,
};

export const OutcomeMark = ({ outcome, size = 20 }: { outcome: Outcome; size?: number }) => (
  <span
    className="mark"
    data-outcome={outcome}
    style={{ width: size, height: size }}
    aria-hidden="true"
  >
    <svg
      width={size * 0.7}
      height={size * 0.7}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.4"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {OUTCOME_PATH[outcome]}
    </svg>
  </span>
);

const STATUS_PATH: Record<ConnectionStatus, ReactNode> = {
  active: <circle cx="12" cy="12" r="4.2" fill="currentColor" stroke="none" />,
  expired: <path d="M12 7.5V12l3 2" />,
  revoked: <path d="M7 17L17 7" />,
};

export const StatusMark = ({ status, size = 20 }: { status: ConnectionStatus; size?: number }) => (
  <span
    className="mark"
    data-status={status}
    style={{ width: size, height: size }}
    aria-hidden="true"
  >
    <svg
      width={size * 0.7}
      height={size * 0.7}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {STATUS_PATH[status]}
    </svg>
  </span>
);

export const Spinner = () => <span className="spinner" aria-hidden="true" />;
