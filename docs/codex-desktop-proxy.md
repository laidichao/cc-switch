# Codex desktop domain proxy (Windows)

This optional feature uses CC Switch's saved HTTP/HTTPS upstream proxy for
Codex sign-in and official HTTPS requests that respect the Windows system proxy,
including OpenAI / ChatGPT browser pages and browser sign-in.
It is disabled by default. It does not install a service, download a core, or
launch Codex. Administrator permission is required only to add/remove the fixed
Windows hosts mapping; the main CC Switch interface retains its normal privilege.

## Use

1. Save an HTTP/HTTPS upstream in **Settings > Advanced > Global upstream proxy**.
2. Enable **Use for Codex desktop sign-in and official requests** in the same section.
3. Approve the hosts update permission prompt, then restart Codex normally. Its backend must support the
   `features.respect_system_proxy` setting (the development version inspected
   during implementation was `0.162.0-alpha.17.2`).
4. Verify sign-in, account details, settings, and an official subscription turn.
   The ready label confirms only the local listener, system PAC, and backend
   configuration key and fixed cloud hosts mapping.

CC Switch publishes a PAC at a private loopback listener. By default, HTTPS requests to
`openai.com`, `chatgpt.com`, `oaistatic.com`, `oaiusercontent.com`, and their
subdomains use this listener; other destinations use `DIRECT`. The listener only
accepts CONNECT to configured hosts on port 443. Existing local model routes are
unchanged. The configured upstream is contacted directly, with its existing TLS
certificate validation and credentials. Target TLS is passed through unchanged.
No target request bodies or account credentials are logged.

## Browser sign-in with the same switch

Keep using the existing **Use for Codex desktop sign-in** switch; no separate
browser proxy setting is required in CC Switch. The global outbound proxy switch
can remain off because this feature independently uses the saved upstream.

After enabling, use a browser configured to follow the Windows system proxy and
reopen the OpenAI or ChatGPT page. With the default list, the same PAC routes HTTPS requests to
`auth.openai.com`, `auth0.openai.com`, `platform.openai.com`, `chatgpt.com`, and
other subdomains of the four domains above through the existing CONNECT listener.
If an existing connection still uses the previous route, restart the browser.
Browser-specific proxy settings or extensions may override the system PAC.

By default, Google sign-in also uses this listener for `accounts.google.com`,
`ssl.gstatic.com`, `www.gstatic.com`, and their subdomains. These entries share
the PAC and CONNECT allowlist and cover Google account pages and their static
resources. See Google's [Identity Services setup](https://developers.google.com/identity/gsi/web/guides/get-google-api-clientid)
and [hostname allowlist](https://support.google.com/a/answer/6334001) for the
account and static-resource hostnames. Other Google destinations and other
identity providers continue to use `DIRECT`; this switch does not proxy every
destination involved in a third-party sign-in flow.
Browser use shares the existing hosts permission and port-conflict requirements.
Local readiness does not confirm a successful browser sign-in.

## Editing the domain list

Edit **Proxy domains** below the existing switch, with one domain per line,
then click **Save**. Entries include their subdomains. Only ASCII DNS names are
accepted (use Punycode for international names); URLs, wildcards, IP addresses,
ports and paths are rejected. Up to 256 entries are supported. Whitespace is
trimmed, blank lines are ignored, and duplicate names are removed after
conversion to lowercase. **Restore defaults** fills the editor with the built-in
OpenAI and Google list; click **Save** to apply it.

The list is stored as a JSON array in the existing `settings` table of
`~/.cc-switch/cc-switch.db`, under `codex_desktop_proxy_domains`. No schema
migration or separate configuration file is needed. Missing settings use the
built-in list; an explicitly saved empty array makes ordinary domains direct
and rejects all ordinary CONNECT destinations. The fixed Codex cloud WebSocket
hosts forwarding remains independent of this list.

The listener reads the saved list for each PAC fetch and each new CONNECT,
including when saved while the proxy is enabled. Invalid input leaves the saved
list unchanged. A browser may cache its PAC or reuse existing connections;
reopen pages or restart the browser to pick up added domains. Removing a domain
immediately prevents new CONNECT tunnels to it, even if the browser has an old
PAC; existing tunnels are not terminated by saving this list.

## Scope and coexistence

- This is domain routing, not process routing: another application visiting the
  same HTTPS domains also uses this proxy. Ordinary video/download destinations
  are not sent to the upstream server.
- Some desktop WebSockets use independent Node transports that do not inherit
  the system PAC. For the observed public cloud WebSocket only,
  `codex-cloud-backend.chatgpt.com` is mapped to `127.0.0.2` and `::1` in hosts.
  CC Switch binds those loopback addresses on port 443 and forwards raw bytes to
  the same hostname through the existing upstream CONNECT implementation.
  Target TLS, SNI, authentication, and WebSocket frames stay end to end; no CA is
  installed and no target TLS is decrypted. Future independent transports or new
  domains are not automatically covered.
- Existing active manual system proxies or PACs cause activation to fail. VPN
  software that changes these settings later takes precedence; CC Switch reports
  the mismatch instead of overwriting the VPN settings. While this feature stays
  enabled, it checks both the WinINET connection settings and the current-user
  proxy fields read by WinHTTP every three seconds. After the external proxy is
  disabled and both views are free of external proxies, CC Switch restores its
  current PAC automatically. VPN routes are not edited.
- While enabled, Windows automatic proxy discovery is temporarily disabled and
  nonmatching domains are direct. The previous flags/PAC are backed up.
- SOCKS remains available for ordinary CC Switch upstream requests. This first
  desktop feature requires HTTP/HTTPS CONNECT. Disable it before clearing the
  upstream or switching to SOCKS.
- Both fixed listeners must bind before configuration changes. Port conflicts,
  existing cloud hosts entries, malformed owned markers, and denied permission
  abort activation. Other hosts entries and their original bytes remain intact.
- The fixed mapping affects all programs resolving this exact hostname, not only
  Codex. Other destinations continue using the existing PAC/domain rules.
- Existing applications may cache proxy decisions. The inspected Codex backend
  caches successful decisions for 60 seconds. Restarting Codex refreshes its
  configuration; switching this setting cannot rewrite an existing connection.

## Restore and failures

Before changing settings, CC Switch writes a recovery record containing the
original system proxy options, original Codex feature key and hosts ownership UUID. It does
not back up tokens, provider credentials, or the whole Codex configuration.
PAC writes and cleanup synchronize the WinINET settings and WinHTTP's
`AutoConfigURL` / `ProxyEnable` fields. An inactive cached WinINET PAC is not
published as an active WinHTTP PAC. Recovery also removes owned PAC addresses
when only one of these views still contains them, preserving external proxies.

Microsoft Store Codex can have an isolated current-user registry view. On
Windows, CC Switch also uses the built-in `Invoke-CommandInDesktopPackage`
interface to run a short-lived PowerShell helper in `OpenAI.Codex` and synchronize
that view. It does not start or restart Codex, install a service, or modify the
Codex installation. No helper is needed if this package is not installed.
Only the local PAC URL is passed; upstream credentials are never passed to the
helper. Existing manual proxies and foreign PACs in the package are preserved.

Package synchronization runs immediately on PAC writes and cleanup, and at most
once every 30 seconds while the system configuration is unchanged. Status reads
reuse the latest result instead of launching processes. A mismatch in the
package prevents the local-ready state from being reported as complete.
The helper runs under the existing lifecycle lock, has a bounded timeout, and
cleans up its temporary script and result files. A Windows Script Host GUI launcher
creates the package PowerShell hidden from the outset, avoiding periodic console
flashes. Windows PowerShell, the Appx module, and Windows Script Host/VBScript
must be available; synchronization failures are reported instead of
silently declaring the proxy ready. Applications can retain proxy or feature
flag caches; an already-open Codex window may still need a user-initiated reload.

Disabling or normally quitting requests administrator permission to remove the
owned hosts block, then restores settings only if their current values
still belong to this feature, then stops the listener and its tunnels. Provider
selection, authentication, and unrelated Codex settings remain under their
existing owners. Changes by another proxy application are not overwritten.

If restoration fails during activation, the listener and recovery record remain
available and the settings page displays the error so disabling can retry.
An abnormal process termination cannot perform cleanup: restoration occurs at
the next CC Switch startup, with a permission prompt if the owned hosts block
remains. Until then the PAC and fixed hosts mapping can point to stopped listeners.
If permission is denied on disable, the listener and recovery record remain so
the user can retry. Normal quit and update/restart cleanup are cancelled on
restoration failure. Disable the feature before uninstalling or downgrading;
removing CC Switch while its hosts mapping remains can leave that domain unavailable.
If the application is forcibly terminated or system exit
does not allow restoration, the next startup performs recovery.
The enable preference is retained across normal quits.

## Validation boundary

Compilation and static checks do not validate real desktop sign-in or prove that
every Codex connection uses the proxy. End-to-end desktop acceptance must be
reported separately from local readiness and upstream reachability.
