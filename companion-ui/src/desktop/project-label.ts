/**
 * A human label for work directories that are generated as session IDs.
 *
 * WorkBuddy 的工作区目录有两代命名：
 * - `2026-11-16-13-46-13`（连字符，旧）；
 * - `2026_11_16_13-46-13`（日期用下划线、时间用连字符，当前版本实测）。
 *
 * 只认第一种时，第二种会原样显示成文件夹名「2026_11_16_13-46-13」，卡片第一行就成了一段
 * 无意义的数字。这里两种都认，仍然保留日期合法性校验（`2026_13_45_99-99-99` 之类必须
 * 继续原样显示，不能编出一个不存在的「任务」）。
 */
const TASK_DIR = /^(\d{4})[-_](\d{2})[-_](\d{2})[-_](\d{2})[-_](\d{2})[-_](\d{2})$/;

export function railProjectLabel(session: {source: string; project?: string}, provider: string): string {
  const project = session.project?.trim();
  if (!project || project === session.source) return provider;
  if (session.source === 'workbuddy') {
    const task = TASK_DIR.exec(project);
    if (task) {
      const [, year, month, day, hour, minute, second] = task;
      const date = new Date(Date.UTC(+year, +month - 1, +day, +hour, +minute, +second));
      if (date.getUTCFullYear() === +year && date.getUTCMonth() + 1 === +month && date.getUTCDate() === +day
        && date.getUTCHours() === +hour && date.getUTCMinutes() === +minute && date.getUTCSeconds() === +second) {
        return `任务 · ${month}/${day} ${hour}:${minute}`;
      }
    }
  }
  return project;
}
