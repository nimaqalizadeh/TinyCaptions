import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import { DEFAULT_SETTINGS } from "../bridge/types";

describe("Caption Overlay Settings", () => {
  it("restores persisted font size and background opacity on launch", async () => {
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      remoteSource: "USB Audio Device",
      contextWords: ["TinyCaptions", "BlackHole"],
      fontSize: 24,
      backgroundOpacity: 0.7,
    };

    render(<App bridge={bridge} />);

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    await waitFor(() => {
      expect(overlay.style.backgroundColor).toBe("rgba(15, 18, 24, 0.7)");
    });

    const captionText = screen.getByText(/ready/i);
    expect(captionText.style.fontSize).toBe("24px");
  });

  it("opens the Settings drawer, refreshes Audio Sources, switches Remote Source, and uses it on Start Session", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.audioSources = [
      { name: "Built-in Microphone", isDefault: true },
      { name: "BlackHole 2ch", isDefault: false },
    ];

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const drawer = screen.getByRole("region", { name: /settings/i });
    expect(drawer).toBeInTheDocument();

    const remoteSelect = screen.getByLabelText(/remote source/i) as HTMLSelectElement;
    await waitFor(() => {
      expect(remoteSelect.value).toBe("BlackHole 2ch");
    });

    // Simulate plugging in a new Audio Source and clicking Refresh
    bridge.audioSources = [
      { name: "Built-in Microphone", isDefault: true },
      { name: "BlackHole 2ch", isDefault: false },
      { name: "Wired Hands-Free Headset", isDefault: false },
    ];

    await user.click(screen.getByRole("button", { name: /refresh/i }));

    await waitFor(() => {
      expect(
        screen.getByRole("option", { name: /wired hands-free headset/i })
      ).toBeInTheDocument();
    });

    await user.selectOptions(remoteSelect, "Wired Hands-Free Headset");

    expect(bridge.settings.remoteSource).toBe("Wired Hands-Free Headset");
    expect(bridge.updateSettingsCalls.at(-1)?.remoteSource).toBe(
      "Wired Hands-Free Headset"
    );

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(bridge.startCalls).toHaveLength(1);
    expect(bridge.startCalls[0]?.remoteSource).toBe("Wired Hands-Free Headset");
  });

  it("edits comma- and newline-separated Context Words, persists them, and supplies them when starting a Session", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const contextInput = screen.getByLabelText(/context words/i);
    await user.type(contextInput, "TinyCaptions, BlackHole\nKubernetes,  ");

    await waitFor(() => {
      expect(bridge.settings.contextWords).toEqual([
        "TinyCaptions",
        "BlackHole",
        "Kubernetes",
      ]);
    });

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(bridge.startCalls).toHaveLength(1);
    expect(bridge.startCalls[0]?.contextWords).toEqual([
      "TinyCaptions",
      "BlackHole",
      "Kubernetes",
    ]);
  });

  it("adjusts font size and constant background opacity with immediate visual updates and persistence", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const fontSlider = screen.getByLabelText(/font size/i);
    fireEvent.change(fontSlider, { target: { value: "26" } });

    const opacitySlider = screen.getByLabelText(/background opacity/i);
    fireEvent.change(opacitySlider, { target: { value: "0.64" } });

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    const captionText = screen.getByText(/ready/i);

    await waitFor(() => {
      expect(captionText.style.fontSize).toBe("26px");
      expect(overlay.style.backgroundColor).toBe("rgba(15, 18, 24, 0.64)");
    });

    expect(bridge.settings.fontSize).toBe(26);
    expect(bridge.settings.backgroundOpacity).toBe(0.64);
  });
});
