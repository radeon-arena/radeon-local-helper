# Beta testing

English | [中文](zh-CN/beta-testing.md)

Radeon Deploy Helper 0.3.1 works on the few machines we own. We are looking for people with other AMD hardware and setups to try it and tell us where it breaks. One session takes about 30–60 minutes, plus model download time.

## Who we are looking for

Any of these is useful; the first two most of all:

- Radeon discrete GPUs: RX 9000 series (RDNA4), RX 7000 series (RDNA3), RX 6000 series (RDNA2), Radeon PRO.
- Windows 10/11 with a discrete Radeon GPU.
- Ryzen AI / Strix Halo laptops and mini PCs.
- Linux distributions other than Ubuntu (Fedora, Arch, openSUSE, Debian and so on).
- Networks where huggingface.co is slow or unreachable.

## What you need

- Windows 10/11 64-bit, or Linux x86_64 with glibc 2.35 or later.
- A Radeon Arena account (sign in with GitHub or email; free).
- Free disk space for a model (from a few GB to tens of GB, depending on what you pick).
- The installer from the [releases page](https://github.com/radeon-arena/radeon-local-helper/releases).

What gets sent: each request to Radeon Arena carries your words and a state file (hardware and software versions, memory and disk space, deployed services, the current step and its result). There is no telemetry. See [Data and privacy](../README.md#data-and-privacy) and the [terms of use](terms-of-use.txt).

The plans change your system after you confirm them (install packages, download models, start services). Read the steps before you approve, and prefer a machine where that is acceptable.

## Scenarios

Do as many as you like, in order. Note anything confusing, slow or wrong, not only crashes.

1. **Install.** Download, check the `.sha256`, install (Windows: pick a language first; Linux: `./install.sh`) and open the app. It opens on Home without signing in; sign in (GitHub or an email code) when it asks.
2. **Look at your machine.** Open the This PC page (Home shows a summary too). Is your GPU, driver/ROCm version and memory shown correctly?
3. **Ask first.** In Assistant, try the example "Which models suit this PC?" Does the answer fit your hardware?
4. **Deploy.** On Home, click **One-click deploy** and pick a model, then a framework; or in Assistant say what you want, for example "Deploy a model for coding" or name a model or framework. Pick from the options, read the plan, confirm, and let it run. If a step fails, try the suggested fix.
5. **Use it.** When it finishes, copy the address from Local services into a client such as Cherry Studio or VS Code, or call it with `curl`, and send a message.
6. **Change it.** In Assistant, ask to switch the model or framework, or to remove what was deployed (for example "Delete the model but keep the framework"). Check that what remains matches what you asked.
7. **Troubleshoot.** On Home, click **Troubleshoot** and describe a problem, paste an error or attach a screenshot.
8. **Optional:** upgrade from an older version; use your own model service in Settings; switch the UI language.

## How to report

Open a [beta test report](https://github.com/radeon-arena/radeon-local-helper/issues/new?template=beta_report.yml) — one per session is fine, even if everything worked. "It worked on my RX 7800 XT on Fedora 41" is a useful report.

For a single clear bug, use the [bug report](https://github.com/radeon-arena/radeon-local-helper/issues/new?template=bug_report.yml) form instead. Remove API keys, tokens and personal data from logs and screenshots. Security problems go through [SECURITY.md](../SECURITY.md), not public issues.

Issues may be written in English or Chinese. We read every report and reply within a few days.
