const MINIMUM_VERSIONS = new Map<number, readonly [minor: number, patch: number]>([
  [22, [24, 0]],
  [24, [24, 0]],
  [26, [15, 0]],
]);

export function formatMinimumSupportedNodeVersions(): string {
  return [...MINIMUM_VERSIONS]
    .map(([major, [minor, patch]]) => `${major}.${minor}.${patch}+`)
    .join(", ");
}

export function isSupportedNodeVersion(version: string): boolean {
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(version);
  if (!match) {
    return false;
  }

  const major = Number(match[1]);
  const minor = Number(match[2]);
  const patch = Number(match[3]);
  const minimum = MINIMUM_VERSIONS.get(major);

  return (
    minimum !== undefined && (minor > minimum[0] || (minor === minimum[0] && patch >= minimum[1]))
  );
}
