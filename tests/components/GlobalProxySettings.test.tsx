import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach } from "vitest";
import { GlobalProxySettings } from "@/components/settings/GlobalProxySettings";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

vi.mock("@/components/settings/GlobalProxyLatencyChart", () => ({
  GlobalProxyLatencyChart: () => null,
}));

const mutateAsyncMock = vi.fn();
const testMutateAsyncMock = vi.fn();
const scanMutateAsyncMock = vi.fn();
const enabledMutateAsyncMock = vi.fn();
const desktopEnabledMutateAsyncMock = vi.fn();
const browserRepairMutateAsyncMock = vi.fn();
const domainsMutateAsyncMock = vi.fn();

vi.mock("@/hooks/useGlobalProxy", () => ({
  useGlobalProxyUrl: () => ({
    data: "http://127.0.0.1:7890",
    isLoading: false,
  }),
  useSetGlobalProxyUrl: () => ({
    mutateAsync: mutateAsyncMock,
    isPending: false,
  }),
  useGlobalProxyEnabled: () => ({ data: true, isLoading: false }),
  useSetGlobalProxyEnabled: () => ({
    mutateAsync: enabledMutateAsyncMock,
    isPending: false,
  }),
  useUpstreamProxyStatus: () => ({
    data: {
      enabled: true,
      proxyUrl: "http://127.0.0.1:7890",
      stats: {
        successful: 0,
        networkFailures: 0,
        httpErrors: 0,
        tunnelSuccessful: 0,
        tunnelFailures: 0,
      },
    },
  }),
  useCodexDesktopProxyStatus: () => ({
    data: {
      supported: true,
      browserPolicyConflicts: [],
      enabled: false,
      running: false,
      systemProxyApplied: false,
      backendConfigApplied: false,
      websocketForwardingApplied: false,
      error: null,
    },
  }),
  useSetCodexDesktopProxyEnabled: () => ({
    mutateAsync: desktopEnabledMutateAsyncMock,
    isPending: false,
  }),
  useRepairBrowserProxyPolicy: () => ({
    mutateAsync: browserRepairMutateAsyncMock,
    isPending: false,
  }),
  useCodexDesktopProxyDomains: () => ({
    data: { domains: [], defaults: [] },
  }),
  useSetCodexDesktopProxyDomains: () => ({
    mutateAsync: domainsMutateAsyncMock,
    isPending: false,
  }),
  useTestProxy: () => ({
    mutateAsync: testMutateAsyncMock,
    isPending: false,
  }),
  useScanProxies: () => ({
    mutateAsync: scanMutateAsyncMock,
    isPending: false,
  }),
}));

describe("GlobalProxySettings", () => {
  beforeEach(() => {
    mutateAsyncMock.mockReset();
    testMutateAsyncMock.mockReset();
    scanMutateAsyncMock.mockReset();
    enabledMutateAsyncMock.mockReset();
    desktopEnabledMutateAsyncMock.mockReset();
    browserRepairMutateAsyncMock.mockReset();
    domainsMutateAsyncMock.mockReset();
  });

  it("renders proxy URL input with saved value", async () => {
    render(<GlobalProxySettings />);

    const urlInput = screen.getByPlaceholderText(
      "http://127.0.0.1:7890 / socks5://127.0.0.1:1080",
    );
    // URL 对象会在末尾添加斜杠
    await waitFor(() => expect(urlInput).toHaveValue("http://127.0.0.1:7890/"));
  });

  it("saves proxy URL when save button is clicked", async () => {
    render(<GlobalProxySettings />);

    const urlInput = screen.getByPlaceholderText(
      "http://127.0.0.1:7890 / socks5://127.0.0.1:1080",
    );

    fireEvent.change(urlInput, { target: { value: "http://localhost:8080" } });

    // 域名列表也有保存按钮；这里点击上方代理地址的保存按钮。
    const saveButton = screen.getAllByRole("button", {
      name: "common.save",
    })[0];
    fireEvent.click(saveButton);

    await waitFor(() => expect(mutateAsyncMock).toHaveBeenCalled());
    // 没有用户名时，URL 不经过 URL 对象解析，所以没有尾部斜杠
    expect(mutateAsyncMock).toHaveBeenCalledWith("http://localhost:8080");
  });

  it("clears proxy URL when clear button is clicked", async () => {
    render(<GlobalProxySettings />);

    const urlInput = screen.getByPlaceholderText(
      "http://127.0.0.1:7890 / socks5://127.0.0.1:1080",
    );

    // Wait for initial value to load
    await waitFor(() => expect(urlInput).toHaveValue("http://127.0.0.1:7890/"));

    // Click clear button
    const clearButton = screen.getByRole("button", {
      name: "settings.globalProxy.clear",
    });
    fireEvent.click(clearButton);

    expect(urlInput).toHaveValue("");
  });
});
