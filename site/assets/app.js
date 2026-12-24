/* OnDeviceGuard Interactive Enhancements (Zero Dependencies) */
(function () {
  "use strict";

  document.documentElement.classList.add("js-enhanced");

  /* 1. Toast helper */
  var toastEl = document.getElementById("copy-toast");
  var toastTimer = null;
  function showToast(message) {
    if (!toastEl) return;
    toastEl.textContent = message;
    toastEl.classList.add("is-visible");
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(function () {
      toastEl.classList.remove("is-visible");
    }, 2200);
  }

  /* 2. Theme toggle */
  var themeBtn = document.getElementById("theme-toggle");
  function applyTheme(theme, persist) {
    document.documentElement.setAttribute("data-theme", theme);
    if (themeBtn) {
      themeBtn.setAttribute("aria-pressed", String(theme === "dark"));
      themeBtn.setAttribute(
        "aria-label",
        theme === "dark" ? "Switch to light mode" : "Switch to dark mode"
      );
    }
    if (persist) {
      try {
        window.localStorage.setItem("odg-theme", theme);
      } catch (_) {}
    }
  }
  if (themeBtn) {
    var current = document.documentElement.getAttribute("data-theme") || "light";
    themeBtn.setAttribute("aria-pressed", String(current === "dark"));
    themeBtn.addEventListener("click", function () {
      var next =
        document.documentElement.getAttribute("data-theme") === "dark" ? "light" : "dark";
      applyTheme(next, true);
    });
  }

  /* 3. Mobile navigation drawer */
  var menuBtn = document.getElementById("mobile-menu-btn");
  var drawer = document.getElementById("mobile-drawer");
  if (menuBtn && drawer) {
    function setDrawer(open) {
      drawer.classList.toggle("is-open", open);
      menuBtn.setAttribute("aria-expanded", String(open));
    }
    menuBtn.addEventListener("click", function () {
      setDrawer(!drawer.classList.contains("is-open"));
    });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && drawer.classList.contains("is-open")) {
        setDrawer(false);
        menuBtn.focus();
      }
    });
    drawer.querySelectorAll("a").forEach(function (link) {
      link.addEventListener("click", function () {
        setDrawer(false);
      });
    });
  }

  /* 4. Accessible Tabs */
  document.querySelectorAll("[data-tabs]").forEach(function (container) {
    var tabs = Array.prototype.slice.call(container.querySelectorAll('[role="tab"]'));
    var panels = Array.prototype.slice.call(container.querySelectorAll('[role="tabpanel"]'));

    function activate(targetId) {
      tabs.forEach(function (tab) {
        var selected = tab.getAttribute("aria-controls") === targetId;
        tab.setAttribute("aria-selected", String(selected));
        tab.tabIndex = selected ? 0 : -1;
      });
      panels.forEach(function (panel) {
        panel.hidden = panel.id !== targetId;
      });
    }

    tabs.forEach(function (tab, index) {
      tab.addEventListener("click", function () {
        activate(tab.getAttribute("aria-controls"));
      });
      tab.addEventListener("keydown", function (event) {
        var nextIdx = null;
        if (event.key === "ArrowRight") nextIdx = (index + 1) % tabs.length;
        else if (event.key === "ArrowLeft") nextIdx = (index - 1 + tabs.length) % tabs.length;
        else if (event.key === "Home") nextIdx = 0;
        else if (event.key === "End") nextIdx = tabs.length - 1;
        if (nextIdx !== null) {
          event.preventDefault();
          tabs[nextIdx].focus();
          activate(tabs[nextIdx].getAttribute("aria-controls"));
        }
      });
    });
  });

  /* 5. Copy-to-Clipboard */
  function copyText(text, btn) {
    function onSuccess() {
      if (btn) {
        var orig = btn.getAttribute("data-orig-label") || btn.textContent.trim();
        btn.setAttribute("data-orig-label", orig);
        btn.classList.add("is-copied");
        var labelSpan = btn.querySelector("[data-copy-label]");
        if (labelSpan) labelSpan.textContent = "Copied";
        window.setTimeout(function () {
          btn.classList.remove("is-copied");
          if (labelSpan) labelSpan.textContent = orig;
        }, 1800);
      }
      showToast("Copied to clipboard");
    }

    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(onSuccess, function () {
        fallbackCopy(text, onSuccess);
      });
    } else {
      fallbackCopy(text, onSuccess);
    }
  }

  function fallbackCopy(text, cb) {
    var ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      document.execCommand("copy");
      cb();
    } catch (_) {}
    document.body.removeChild(ta);
  }

  document.addEventListener("click", function (event) {
    var btn = event.target.closest("[data-copy-target], [data-copy-text]");
    if (!btn) return;
    var direct = btn.getAttribute("data-copy-text");
    if (direct !== null) {
      copyText(direct, btn);
      return;
    }
    var targetId = btn.getAttribute("data-copy-target");
    var el = targetId ? document.getElementById(targetId) : null;
    if (el) {
      copyText(el.textContent.trim(), btn);
    }
  });

  /* 6. Scroll Reveal Observer */
  var reveals = document.querySelectorAll(".reveal");
  if ("IntersectionObserver" in window && reveals.length > 0) {
    var observer = new IntersectionObserver(
      function (entries) {
        entries.forEach(function (entry) {
          if (entry.isIntersecting) {
            entry.target.classList.add("is-visible");
            observer.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.01, rootMargin: "0px 0px 48px 0px" }
    );
    reveals.forEach(function (el) {
      observer.observe(el);
    });
  } else {
    reveals.forEach(function (el) {
      el.classList.add("is-visible");
    });
  }

  /* 7. Hero Interactive Synthetic Redaction Visualizer */
  var demoCard = document.getElementById("hero-demo");
  var demoInput = document.getElementById("demo-input");
  var demoOutput = document.getElementById("demo-output");
  var demoDecision = document.getElementById("demo-decision");
  var demoFindings = document.getElementById("demo-findings");

  if (demoCard && demoInput && demoOutput && demoDecision && demoFindings) {
    var PRESETS = {
      card: "Refund card 4111 1111 1111 1111 for synthetic order #4082.",
      github: "CI token leaked: ghp_1234567890abcdef1234567890abcdef1234 in draft.",
      india: "Synthetic PAN ABCDE1234F and email demo@example.invalid in ticket.",
      iban: "Wire synthetic settlement to DE89 3704 0044 0532 0130 00.",
      secret: "api_key = sk-proj-SyntheticDemoKey9876543210abcdef",
      clean: "Please check order #4082 shipped yesterday. No sensitive values here."
    };

    function luhnValid(digits) {
      if (digits.length < 13 || digits.length > 19 || /^0+$/.test(digits)) return false;
      var sum = 0;
      var alt = false;
      for (var i = digits.length - 1; i >= 0; i--) {
        var n = digits.charCodeAt(i) - 48;
        if (alt) {
          n *= 2;
          if (n > 9) n -= 9;
        }
        sum += n;
        alt = !alt;
      }
      return sum % 10 === 0;
    }

    function ibanMod97(raw) {
      var clean = raw.replace(/\s+/g, "").toUpperCase();
      if (clean.length < 15 || clean.length > 34) return false;
      var rearranged = clean.slice(4) + clean.slice(0, 4);
      var expanded = "";
      for (var i = 0; i < rearranged.length; i++) {
        var code = rearranged.charCodeAt(i);
        expanded += code >= 65 && code <= 90 ? String(code - 55) : rearranged[i];
      }
      var rem = 0;
      for (var j = 0; j < expanded.length; j++) {
        rem = (rem * 10 + (expanded.charCodeAt(j) - 48)) % 97;
      }
      return rem === 1;
    }

    function scanSynthetic(text) {
      var rules = [
        {
          id: "githubPat@v1",
          label: "GITHUB_PAT",
          re: /\b(?:ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9]{22}_[A-Za-z0-9]{59})\b/g
        },
        {
          id: "openAiKey@v1",
          label: "OPEN_AI_KEY",
          re: /\bsk-(?:proj|svcacct)-[A-Za-z0-9_-]{20,}\b/g
        },
        {
          id: "stripeKey@v1",
          label: "STRIPE_KEY",
          re: /\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}\b/g
        },
        {
          id: "iban@v1",
          label: "IBAN",
          re: /\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){3,7}(?: ?[A-Z0-9]{1,4})?\b/g,
          validate: ibanMod97
        },
        {
          id: "paymentCard@v1",
          label: "PAYMENT_CARD",
          re: /\b(?:\d[ -]?){13,19}\b/g,
          validate: function (m) {
            return luhnValid(m.replace(/[ -]/g, ""));
          }
        },
        {
          id: "usSsn@v1",
          label: "US_SSN",
          re: /\b(?!000|666|9\d\d)\d{3}-(?!00)\d{2}-(?!0000)\d{4}\b/g
        },
        {
          id: "indiaPan@v1",
          label: "INDIA_PAN",
          re: /\b[A-Z]{3}[ABCFGHLJPT][A-Z]\d{4}[A-Z]\b/g
        },
        {
          id: "emailAddress@v1",
          label: "EMAIL_ADDRESS",
          re: /\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b/g
        },
        {
          id: "labeledSecret@v1",
          label: "LABELED_SECRET",
          re: /\b(?:password|passwd|api[_-]?key|secret|token)\s*[:=]\s*["']?([^\s"']{6,})["']?/gi
        }
      ];

      var matches = [];
      rules.forEach(function (rule) {
        rule.re.lastIndex = 0;
        var m;
        while ((m = rule.re.exec(text)) !== null) {
          var raw = m[0];
          if (rule.validate && !rule.validate(raw)) continue;
          matches.push({
            start: m.index,
            end: m.index + raw.length,
            id: rule.id,
            label: rule.label
          });
        }
      });

      matches.sort(function (a, b) {
        return a.start - b.start || b.end - a.end;
      });
      var merged = [];
      matches.forEach(function (item) {
        if (!merged.length || item.start >= merged[merged.length - 1].end) {
          merged.push(item);
        }
      });
      return merged;
    }

    function renderDemo(triggerSweep) {
      var text = demoInput.value;
      if (triggerSweep) {
        demoCard.classList.remove("is-scanning");
        void demoCard.offsetWidth;
        demoCard.classList.add("is-scanning");
      }

      var findings = scanSynthetic(text);
      demoOutput.textContent = "";
      demoFindings.textContent = "";

      if (findings.length === 0) {
        demoDecision.setAttribute("data-state", "allow");
        demoDecision.textContent = "complete / allow";
        demoOutput.textContent = text || "(empty snapshot)";
        var cleanBadge = document.createElement("span");
        cleanBadge.className = "finding-badge";
        cleanBadge.textContent = "0 findings · all preview checks passed";
        demoFindings.appendChild(cleanBadge);
        return;
      }

      demoDecision.setAttribute("data-state", "redact");
      demoDecision.textContent = "complete / redact";

      var cursor = 0;
      findings.forEach(function (f) {
        if (f.start > cursor) {
          demoOutput.appendChild(document.createTextNode(text.slice(cursor, f.start)));
        }
        var tok = document.createElement("span");
        tok.className = "redacted-token";
        tok.textContent = "[REDACTED_" + f.label + "]";
        demoOutput.appendChild(tok);
        cursor = f.end;

        var badge = document.createElement("span");
        badge.className = "finding-badge";
        badge.textContent = f.id + " [" + f.start + ".." + f.end + "]";
        demoFindings.appendChild(badge);
      });
      if (cursor < text.length) {
        demoOutput.appendChild(document.createTextNode(text.slice(cursor)));
      }
    }

    demoCard.querySelectorAll("[data-preset]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var key = btn.getAttribute("data-preset");
        if (!PRESETS[key]) return;
        demoCard.querySelectorAll("[data-preset]").forEach(function (b) {
          b.classList.toggle("is-active", b === btn);
        });
        demoInput.value = PRESETS[key];
        renderDemo(true);
      });
    });

    demoInput.addEventListener("input", function () {
      renderDemo(false);
    });
    renderDemo(false);
  }

  /* 8. Lightweight Client-Side Syntax Highlighter (for dynamic Policy Composer) */
  function escapeHtml(str) {
    return str
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function highlightCode(text, lang) {
    var pattern;
    if (lang === "json") {
      pattern =
        /("(?:\\.|[^"\\])*")(\s*:)|("(?:\\.|[^"\\])*")|\b(true|false|null)\b|\b(\d+(?:\.\d+)?)\b|([{}\[\],:])/g;
      var jOut = "";
      var jLast = 0;
      var jm;
      while ((jm = pattern.exec(text)) !== null) {
        if (jm.index > jLast) jOut += escapeHtml(text.slice(jLast, jm.index));
        if (jm[1]) {
          jOut += '<span class="tok-property">' + escapeHtml(jm[1]) + "</span>" + escapeHtml(jm[2]);
        } else if (jm[3]) {
          jOut += '<span class="tok-string">' + escapeHtml(jm[3]) + "</span>";
        } else if (jm[4]) {
          jOut += '<span class="tok-keyword">' + escapeHtml(jm[4]) + "</span>";
        } else if (jm[5]) {
          jOut += '<span class="tok-number">' + escapeHtml(jm[5]) + "</span>";
        } else if (jm[6]) {
          jOut += '<span class="tok-operator">' + escapeHtml(jm[6]) + "</span>";
        }
        jLast = pattern.lastIndex;
      }
      if (jLast < text.length) jOut += escapeHtml(text.slice(jLast));
      return jOut;
    }

    pattern =
      /(\/\/[^\n]*)|('(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*")|\b(import|final|const|return|async|await|if|else|try|finally|void|null|true|false)\b|([a-zA-Z_][a-zA-Z0-9_]*)(\s*:)|\b([A-Z][A-Za-z0-9_]*)\b|\b([a-z_][A-Za-z0-9_]*)(?=\s*\()|\b(\d+(?:\.\d+)?)\b/g;
    var out = "";
    var last = 0;
    var m;
    while ((m = pattern.exec(text)) !== null) {
      if (m.index > last) out += escapeHtml(text.slice(last, m.index));
      if (m[1]) out += '<span class="tok-comment">' + escapeHtml(m[1]) + "</span>";
      else if (m[2]) out += '<span class="tok-string">' + escapeHtml(m[2]) + "</span>";
      else if (m[3]) out += '<span class="tok-keyword">' + escapeHtml(m[3]) + "</span>";
      else if (m[4]) {
        out += '<span class="tok-property">' + escapeHtml(m[4]) + "</span>" + escapeHtml(m[5]);
      } else if (m[6]) out += '<span class="tok-type">' + escapeHtml(m[6]) + "</span>";
      else if (m[7]) out += '<span class="tok-function">' + escapeHtml(m[7]) + "</span>";
      else if (m[8]) out += '<span class="tok-number">' + escapeHtml(m[8]) + "</span>";
      last = pattern.lastIndex;
    }
    if (last < text.length) out += escapeHtml(text.slice(last));
    return out;
  }

  /* 8b. Interactive Policy Composer */
  var policyRoot = document.getElementById("policy-composer");
  if (policyRoot) {
    var dartOut = document.getElementById("composer-dart");
    var jsonOut = document.getElementById("composer-json");
    var PACK_DART = {
      "baseline.supportedPiiAndSecrets@v1": "GuardPacks.baseline.supportedPiiAndSecrets.v1",
      "identity.all@v1": "GuardPacks.identity.all.v1",
      "identity.india@v1": "GuardPacks.identity.india.v1",
      "financial.all@v1": "GuardPacks.financial.all.v1",
      "contact.all@v1": "GuardPacks.contact.all.v1",
      "credentials.all@v1": "GuardPacks.credentials.all.v1",
      "contextual.labeledSecrets@v1": "GuardPacks.contextual.labeledSecrets.v1",
      "moderation.all@v1": "GuardPacks.moderation.all.v1"
    };

    function updatePolicy() {
      var selected = [];
      policyRoot.querySelectorAll('input[name="pack"]:checked').forEach(function (cb) {
        selected.push(cb.value);
      });
      if (!selected.length) selected.push("baseline.supportedPiiAndSecrets@v1");
      var mandatory = policyRoot.querySelector('input[name="mandatory-creds"]');
      var hasMandatory = mandatory && mandatory.checked;
      var profilePacks = selected.filter(function (id) {
        return !hasMandatory || id !== "credentials.all@v1";
      });
      if (!profilePacks.length) profilePacks.push("financial.all@v1");

      var dartLines = ["final config = GuardConfig("];
      if (hasMandatory) {
        dartLines.push("  mandatoryPacks: [GuardPacks.credentials.all.v1],");
      }
      dartLines.push("  profiles: {");
      dartLines.push("    'appDefault': GuardPlan.compose([");
      profilePacks.forEach(function (id) {
        dartLines.push("      " + (PACK_DART[id] || "GuardPack.ref('" + id + "')") + ",");
      });
      dartLines.push("    ]),");
      dartLines.push("  },");
      dartLines.push(");");
      if (dartOut) dartOut.innerHTML = highlightCode(dartLines.join("\n"), "dart");

      var doc = {
        schemaVersion: 2,
        id: "app-default",
        version: "1",
        mandatory: hasMandatory ? ["credentials.all@v1"] : [],
        packs: profilePacks
      };
      if (jsonOut) jsonOut.innerHTML = highlightCode(JSON.stringify(doc, null, 2), "json");
    }

    policyRoot.addEventListener("change", updatePolicy);
    updatePolicy();
  }

  /* 9. Catalog Search & Category Filter */
  var catalogSearch = document.getElementById("catalog-search");
  var detectorRows = document.querySelectorAll("[data-detector-row]");
  var packRows = document.querySelectorAll("[data-pack-row]");
  var filterPills = document.querySelectorAll("[data-category-filter]");
  var resultCount = document.getElementById("catalog-count");
  var activeCategory = "all";

  function filterCatalog() {
    if (!detectorRows.length) return;
    var query = catalogSearch ? catalogSearch.value.trim().toLowerCase() : "";
    var visibleDetectors = 0;
    detectorRows.forEach(function (row) {
      var cat = row.getAttribute("data-category") || "";
      var haystack = (row.getAttribute("data-search") || "").toLowerCase();
      var show = (activeCategory === "all" || cat === activeCategory) && haystack.indexOf(query) !== -1;
      row.hidden = !show;
      if (show) visibleDetectors++;
    });
    var visiblePacks = 0;
    packRows.forEach(function (row) {
      var haystack = (row.getAttribute("data-search") || "").toLowerCase();
      var show = haystack.indexOf(query) !== -1;
      row.hidden = !show;
      if (show) visiblePacks++;
    });
    if (resultCount) {
      resultCount.textContent =
        visibleDetectors + " detectors · " + visiblePacks + " packs shown";
    }
  }

  if (catalogSearch) {
    catalogSearch.addEventListener("input", filterCatalog);
  }
  filterPills.forEach(function (pill) {
    pill.addEventListener("click", function () {
      activeCategory = pill.getAttribute("data-category-filter") || "all";
      filterPills.forEach(function (p) {
        p.classList.toggle("is-active", p === pill);
      });
      filterCatalog();
    });
  });

  /* 10. Interactive Prompt Customizer (/prompts/) */
  var customizer = document.getElementById("prompt-customizer");
  var customPromptOut = document.getElementById("custom-prompt-output");
  if (customizer && customPromptOut) {
    var baseUrl = customizer.getAttribute("data-base-url") || "https://dhruv1110.github.io/OnDeviceGuard";
    var sdkVersion = customizer.getAttribute("data-sdk-version") || "0.1.0-beta.3";

    function updatePrompt() {
      var platform = customizer.querySelector("#pc-platform").value;
      var workflow = customizer.querySelector("#pc-workflow").value;
      var trigger = customizer.querySelector("#pc-trigger").value;
      var packs = [];
      customizer.querySelectorAll('input[name="pc-pack"]:checked').forEach(function (cb) {
        packs.push(cb.value);
      });
      if (!packs.length) packs.push("baseline.supportedPiiAndSecrets@v1");

      var platformInstall = {
        Flutter:
          "Flutter (`ondevice_guard: " +
          sdkVersion +
          "`, iOS 15+, Android minSdk 24 with abiFilters arm64-v8a/x86_64 and disable-abi-filtering=true)",
        Swift:
          "Swift / Apple (SPM exact version `" +
          sdkVersion +
          "` from https://github.com/dhruv1110/OnDeviceGuard, iOS 15+)",
        Kotlin:
          "Kotlin / Android (`io.github.dhruv1110:ondevice-guard:" +
          sdkVersion +
          "` from Maven Central, minSdk 24, arm64-v8a/x86_64)",
        Rust: "Rust (`ondevice-guard-core` v" + sdkVersion + ", pinned Rust toolchain)"
      }[platform];

      var lines = [
        "Integrate OnDeviceGuard (" + platformInstall + ") into this repository.",
        "",
        "1. Read the canonical AI docs first:",
        "   - " + baseUrl + "/llms.txt",
        "   - " + baseUrl + "/agents.txt",
        "   - " + baseUrl + "/capabilities.json",
        "",
        "2. Before editing any code, inspect this codebase for user-facing text inputs, forms, AI prompt composers, exports, retries, shortcuts, and background save/send paths.",
        "   Present the 5-question OnDeviceGuard configuration questionnaire prefilled with what you found, and wait for my confirmation on the field-to-profile matrix.",
        "",
        "3. Target configuration to propose & confirm:",
        "   - Platform: " + platform,
        "   - Workflow style: " + workflow,
        "   - Feedback trigger: " + trigger,
        "   - Candidate pinned packs: " + packs.join(", "),
        "",
        "4. Non-negotiable guardrails:",
        "   - Keep every check local and deterministic; never add network calls, telemetry, or model downloads.",
        "   - Fail closed: incomplete, canceled, busy, or failed checks must NEVER approve or send original text.",
        "   - Never log raw input, findings, policy configs, reports, or native exception text.",
        "   - Use only synthetic test inputs (never real PII or live credentials).",
        "   - Explicitly release handles and await engine shutdown on every exit path.",
        "",
        "5. Before finishing, verify synthetic clean input, a synthetic hit per selected pack, a nearby negative, a failed/incomplete hold with zero side effects, and report exactly which checks ran."
      ];
      customPromptOut.textContent = lines.join("\n");
    }

    customizer.addEventListener("change", updatePrompt);
    updatePrompt();
  }
})();
