// The links work without JavaScript. Only offer a hint when Windows and
// the processor are both explicit. Legacy user agents may hide Arm CPUs.
(async () => {
  const ua = navigator.userAgentData;
  if (!ua?.getHighEntropyValues || ua.mobile || ua.platform !== "Windows") return;
  try {
    const { architecture, bitness } = await ua.getHighEntropyValues(["architecture", "bitness"]);
    if (bitness !== "64" || !["x86", "arm"].includes(architecture)) return;
    const target = architecture === "arm" ? "arm64" : "x64";
    document.getElementById(target).querySelector("small").hidden = false;
  } catch {
    // Device hints are optional. Do not redirect or hide the other installer.
  }
})();
