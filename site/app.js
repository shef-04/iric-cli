/**
 * iric-cli GitHub Pages インタラクティブ制御スクリプト
 * - コピーボタンのクリップボード連携
 * - ベンチマーク／クックブックのタブ切り替え
 * - スクロール位置に応じたサイドバー目次のハイライト追従
 */

document.addEventListener("DOMContentLoaded", () => {
  initCopyButtons();
  initTabGroups();
  initSidebarSpy();
});

/**
 * すべての `.copy-btn` に対して、対象コードブロックの内容コピー処理を設定する。
 */
function initCopyButtons() {
  const buttons = document.querySelectorAll(".copy-btn");

  buttons.forEach((button) => {
    button.addEventListener("click", async () => {
      const codeBox = button.closest(".code-box");
      if (!codeBox) return;

      const codeEl = codeBox.querySelector("pre code") || codeBox.querySelector("pre");
      if (!codeEl) return;

      const rawText = codeEl.textContent || "";

      try {
        await navigator.clipboard.writeText(rawText.trimEnd());
        showCopiedFeedback(button);
      } catch (_err) {
        // クリップボード API が非対応または制限されている環境向けのフォールバック
        const textarea = document.createElement("textarea");
        textarea.value = rawText.trimEnd();
        textarea.style.position = "fixed";
        textarea.style.opacity = "0";
        document.body.appendChild(textarea);
        textarea.select();
        document.execCommand("copy");
        document.body.removeChild(textarea);
        showCopiedFeedback(button);
      }
    });
  });
}

/**
 * コピー完了後にボタンラベルを一時的に変更して視覚フィードバックを返す。
 * @param {HTMLButtonElement} button
 */
function showCopiedFeedback(button) {
  const original = button.dataset.label || button.textContent;
  button.dataset.label = original;
  button.textContent = "コピー済み";
  button.classList.add("copied");

  window.setTimeout(() => {
    button.textContent = original;
    button.classList.remove("copied");
  }, 1600);
}

/**
 * `.tab-container` 単位でタブボタンとパネルの表示切り替えを制御する。
 */
function initTabGroups() {
  const containers = document.querySelectorAll("[data-tab-group]");

  containers.forEach((container) => {
    const buttons = container.querySelectorAll(".tab-btn");
    const panels = container.querySelectorAll(".tab-panel");

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        const targetId = btn.dataset.tabTarget;
        if (!targetId) return;

        buttons.forEach((b) => b.classList.remove("active"));
        panels.forEach((p) => p.classList.remove("active"));

        btn.classList.add("active");
        const targetPanel = container.querySelector(`[data-tab-panel="${targetId}"]`);
        if (targetPanel) {
          targetPanel.classList.add("active");
        }
      });
    });
  });
}

/**
 * マニュアル内の各見出しブロックのスクロール位置を監視し、左サイドバーのリンクを活性化する。
 */
function initSidebarSpy() {
  const sidebarLinks = Array.from(document.querySelectorAll(".docs-sidebar a[href^='#']"));
  if (sidebarLinks.length === 0) return;

  const targetSections = sidebarLinks
    .map((link) => {
      const id = link.getAttribute("href")?.slice(1);
      const element = id ? document.getElementById(id) : null;
      return element ? { link, element } : null;
    })
    .filter(Boolean);

  if (targetSections.length === 0) return;

  const observer = new IntersectionObserver(
    (entries) => {
      // 表示領域に入った最上部のセクションをアクティブにする
      const visible = entries
        .filter((entry) => entry.isIntersecting)
        .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);

      if (visible.length > 0) {
        const activeId = visible[0].target.id;
        sidebarLinks.forEach((link) => {
          const isMatch = link.getAttribute("href") === `#${activeId}`;
          link.classList.toggle("active", isMatch);
        });
      }
    },
    {
      rootMargin: "-90px 0px -65% 0px",
      threshold: 0.01,
    }
  );

  targetSections.forEach(({ element }) => observer.observe(element));
}
