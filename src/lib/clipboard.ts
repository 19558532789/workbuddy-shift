/** 尽力写入剪贴板；不可用 / 被拒返回 `false`，本身不抛错。 */
export async function writeClipboardText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
