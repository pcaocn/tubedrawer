const paths = {
  terminal: "M3 4h18v16H3z M6.5 8l3 3-3 3 M12 15h5",
  tray: "M3 13l3-8h12l3 8v6H3z M3 13h5l2 3h4l2-3h5",
  done: "M21 12a9 9 0 1 1-4-7 M8 11l4 4 9-10",
  gear: "M10 3h4l1 3 3 1 3 3-2 3 1 3-3 3-3-1-3 2-3-2-3-1v-4l-2-3 2-3 3-1z M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  folder: "M3 7V5h6l2 2h10v12H3z",
  paste: "M9 5H6v16h13V5h-3 M9 3h6v4H9z",
  cancel: "M7 7l10 10 M17 7L7 17",
  retry: "M4 10a8 8 0 1 1 1 7 M4 4v6h6",
  sun: "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0z M12 2v2 M12 20v2 M2 12h2 M20 12h2 M5 5l1.5 1.5 M17.5 17.5L19 19 M5 19l1.5-1.5 M17.5 6.5L19 5",
  moon: "M20.7 13.2A9 9 0 0 1 10.8 3.3a8.8 8.8 0 1 0 9.9 9.9z",
  trash: "M3.5 6.5h17 M9 6.5V4h6v2.5 M6 6.5l1 14h10l1-14 M10 10v7 M14 10v7",
  play: "M8 5l12 7-12 7z",
  down: "M6 9l6 6 6-6",
  link: "M10 14l4-4 M9 16l-2 2a4 4 0 0 1-6-6l4-4a4 4 0 0 1 6 0 M15 8l2-2a4 4 0 0 1 6 6l-4 4a4 4 0 0 1-6 0",
} as const;
export function Icon({
  name,
  size = 18,
}: {
  name: keyof typeof paths;
  size?: number;
}) {
  return (
    <svg
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={paths[name]} />
    </svg>
  );
}
