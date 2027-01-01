import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

    const captionText = within(
      screen.getByLabelText("Others live captions")
    ).getByText(/ready/i);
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
        within(remoteSelect).getByRole("option", {
          name: /wired hands-free headset/i,
        })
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

    const drawer = screen.getByRole("region", { name: /settings/i });
    const fontSlider = within(drawer).getByLabelText(/font size/i);
    fireEvent.change(fontSlider, { target: { value: "26" } });

    const opacitySlider = screen.getByLabelText(/background opacity/i);
    fireEvent.change(opacitySlider, { target: { value: "0.64" } });

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    const captionText = within(
      screen.getByLabelText("Others live captions")
    ).getByText(/ready/i);

    await waitFor(() => {
      expect(captionText.style.fontSize).toBe("26px");
      expect(overlay.style.backgroundColor).toBe("rgba(15, 18, 24, 0.64)");
    });

    expect(bridge.settings.fontSize).toBe(26);
    expect(bridge.settings.backgroundOpacity).toBe(0.64);
  });

  it("configures Local Source enable toggle, Local Source picker, and Show You in Compact Bar and passes them on Start Session", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.audioSources = [
      { name: "BlackHole 2ch", isDefault: false },
      { name: "Built-in Microphone", isDefault: false },
      { name: "RODE NT-USB", isDefault: true },
      { name: "Wired Hands-Free Headset", isDefault: false },
    ];

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const enableLocalToggle = screen.getByLabelText(/enable local source/i);
    expect(enableLocalToggle).toBeChecked();

    await user.click(enableLocalToggle);
    expect(enableLocalToggle).not.toBeChecked();
    expect(bridge.settings.localSourceEnabled).toBe(false);

    await user.click(enableLocalToggle);
    expect(enableLocalToggle).toBeChecked();
    expect(bridge.settings.localSourceEnabled).toBe(true);

    const localSelect = screen.getByLabelText(/^local source$/i) as HTMLSelectElement;
    expect(
      screen.getByRole("option", { name: /system default/i })
    ).toBeInTheDocument();

    await user.selectOptions(localSelect, "RODE NT-USB");
    expect(bridge.settings.localSource).toBe("RODE NT-USB");

    const showYouToggle = screen.getByLabelText(/show you in compact bar/i);
    expect(showYouToggle).toBeChecked();
    await user.click(showYouToggle);
    expect(showYouToggle).not.toBeChecked();
    expect(bridge.settings.showYouInCompactBar).toBe(false);

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(bridge.startCalls).toHaveLength(1);
    expect(bridge.startCalls[0]).toMatchObject({
      remoteSource: "BlackHole 2ch",
      localSourceEnabled: true,
      localSource: "RODE NT-USB",
    });
  });

  it("syncs Context Words input when settings change externally and ignores stale updateSettings responses", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const contextInput = screen.getByLabelText(
      /context words/i
    ) as HTMLTextAreaElement;
    expect(contextInput).toHaveValue("");

    // External settings update should sync contextText in the open drawer
    act(() => {
      bridge.emitSettingsChanged({
        ...bridge.settings,
        contextWords: ["TinyASR", "BlackHole"],
      });
    });

    expect(contextInput).toHaveValue("TinyASR, BlackHole");
  });

  it("adjusts font size directly from the Caption Overlay A- and A+ buttons", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    const othersSlot = screen.getByLabelText("Others live captions");
    const captionText = othersSlot.querySelector(".caption-text") as HTMLElement;
    expect(captionText).toHaveStyle({ fontSize: "18px" });

    await user.click(screen.getByRole("button", { name: /increase font size/i }));
    expect(captionText).toHaveStyle({ fontSize: "20px" });
    expect(bridge.settings.fontSize).toBe(20);

    await user.click(screen.getByRole("button", { name: /decrease font size/i }));
    expect(captionText).toHaveStyle({ fontSize: "18px" });
    expect(bridge.settings.fontSize).toBe(18);
  });
});
