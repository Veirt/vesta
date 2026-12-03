import { describe, expect, it } from "vite-plus/test";
import { formatBytesAuto, formatTransferRate } from "@/shared/lib/format";

describe("byte and transfer rate formatting", () => {
  it("formats zero and negative sizes cleanly", () => {
    expect(formatBytesAuto(0)).toBe("0 B");
    expect(formatBytesAuto(-128)).toBe("0 B");
    expect(formatTransferRate(0)).toBe("0 B/s");
  });

  it("scales byte counts across B, KB, MB, GB, and TB", () => {
    expect(formatBytesAuto(512)).toBe("512 B");
    expect(formatBytesAuto(1_536)).toBe("1.5 KB");
    expect(formatBytesAuto(12 * 1_048_576)).toBe("12.0 MB");
    expect(formatBytesAuto(256 * 1_048_576)).toBe("256 MB");
    expect(formatBytesAuto(2.5 * 1_073_741_824)).toBe("2.5 GB");
  });

  it("formats transfer speeds with /s suffix", () => {
    expect(formatTransferRate(18_432_000)).toBe("17.6 MB/s");
    expect(formatTransferRate(420_000)).toBe("410 KB/s");
  });
});
