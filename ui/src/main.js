import { requestAccess, signTransaction } from "@stellar/freighter-api";
import {
  CONTRACT_ID,
  DEFAULT_TOKEN,
  EXPLORER,
  addr,
  formatAmount,
  i128Vec,
  invoke,
  payeeVec,
  statusOf,
  tokenMeta,
  u32,
  view,
} from "./chain.js";

const STATUS_AR = {
  Pending: "بانتظار الصرف",
  Requested: "طلب صرف",
  Released: "مصروف",
  Refunded: "مُرتجع",
};

const state = { address: null, escrow: null };

const $ = (id) => document.getElementById(id);
const short = (a) => (a ? `${a.slice(0, 6)}…${a.slice(-4)}` : "");

function setMsg(el, text, isError = false) {
  el.textContent = text;
  el.classList.toggle("error", isError);
}

// ---- wallet ----------------------------------------------------------------

/** The browser wallet, behind the same signer shape a keypair has. */
async function freighterSign(xdr, { networkPassphrase, address }) {
  const signed = await signTransaction(xdr, { networkPassphrase, address });
  if (signed.error) throw new Error(signed.error.message || String(signed.error));
  return signed.signedTxXdr;
}

async function connect() {
  const btn = $("connect");
  btn.disabled = true;
  try {
    const res = await requestAccess();
    if (res.error) throw new Error(res.error.message || String(res.error));
    state.address = res.address;
    btn.textContent = short(state.address);
    $("net-badge").textContent = "شبكة الاختبار · متصل";
    $("net-badge").classList.remove("warn");
    if (state.escrow) await openEscrow(state.escrow.id);
    else await loadList();
  } catch (err) {
    btn.textContent = "اربط المحفظة";
    $("net-badge").textContent = "المحفظة غير متاحة";
    $("net-badge").classList.add("warn");
  } finally {
    btn.disabled = false;
  }
}

async function send(fn, args, msgEl) {
  if (!state.address) throw new Error("اربط المحفظة أولاً.");
  const hash = await invoke(fn, args, {
    sign: freighterSign,
    address: state.address,
    onHash: (h) => setMsg(msgEl, `أُرسلت المعاملة: ${h.slice(0, 12)}…`),
  });
  return hash;
}

// ---- rendering -------------------------------------------------------------

async function renderEscrowCard(e) {
  const meta = await tokenMeta(e.token);
  const done = e.milestones.filter((m) => statusOf(m.status) === "Released").length;
  const pct = Math.round((done / e.milestones.length) * 100);
  const card = document.createElement("article");
  card.className = "escrow";
  card.innerHTML = `
    <div class="top">
      <span class="amount">${formatAmount(e.total, meta)}</span>
      <span class="who">عقد ${e.id}</span>
    </div>
    <div class="who">المستقل ${short(e.freelancer)}</div>
    <div class="progress"><span style="width:${pct}%"></span></div>
    <div class="who">${done} من ${e.milestones.length} مراحل مصروفة${e.funded ? "" : " · بانتظار التمويل"}</div>
  `;
  card.addEventListener("click", () => openEscrow(e.id));
  return card;
}

async function loadList() {
  const box = $("escrows");
  box.innerHTML = "";
  try {
    const count = await view("escrow_count");
    if (!count) {
      box.innerHTML = `<p class="hint">لا توجد عقود بعد على هذه الشبكة.</p>`;
      return;
    }
    for (let id = 0; id < count; id += 1) {
      const e = await view("get_escrow", [u32(id)]);
      box.appendChild(await renderEscrowCard(e));
    }
  } catch (err) {
    box.innerHTML = `<p class="msg error">تعذّر قراءة العقود: ${err.message}</p>`;
  }
}

async function openEscrow(id) {
  showTab("escrow");
  const msg = $("e-msg");
  setMsg(msg, "");
  try {
    const e = await view("get_escrow", [u32(id)]);
    const meta = await tokenMeta(e.token);
    state.escrow = e;
    state.escrowMeta = meta;
    $("e-title").textContent = `عقد ${e.id}`;
    $("e-meta").innerHTML = `
      <span>الإجمالي <b>${formatAmount(e.total, meta)}</b></span>
      <span>صاحب العمل <b>${short(e.client)}</b></span>
      <span>المستقل <b>${short(e.freelancer)}</b></span>
      <span>الحالة <b>${e.funded ? "ممول" : "غير ممول"}</b></span>
    `;
    renderMilestones(e, meta);
  } catch (err) {
    setMsg(msg, `تعذّر فتح العقد: ${err.message}`, true);
  }
}

function renderMilestones(e, meta) {
  const box = $("e-milestones");
  box.innerHTML = "";
  const isClient = state.address === e.client;
  const isWorker = state.address === e.freelancer;

  e.milestones.forEach((m, index) => {
    const st = statusOf(m.status);
    const row = document.createElement("div");
    row.className = "milestone";
    const actions = document.createElement("div");
    actions.className = "actions";

    if (e.funded && isWorker && st === "Pending") {
      actions.appendChild(actionBtn("اطلب الصرف", "btn small", async () => {
        await send("request_release", [u32(e.id), u32(index), addr(e.freelancer)], $("e-msg"));
        await openEscrow(e.id);
      }));
    }
    if (e.funded && isClient && (st === "Pending" || st === "Requested")) {
      actions.appendChild(actionBtn("اصرف", "btn small", async () => {
        await send("release", [u32(e.id), u32(index), addr(e.client)], $("e-msg"));
        await openEscrow(e.id);
      }));
    }
    if (e.funded && st === "Requested") {
      actions.appendChild(actionBtn("استلام بعد المدة", "btn small ghost", async () => {
        await send("claim_after_grace", [u32(e.id), u32(index)], $("e-msg"));
        await openEscrow(e.id);
      }));
    }
    if (e.funded && isClient && st === "Pending") {
      actions.appendChild(actionBtn("استرجاع", "btn small danger", async () => {
        await send("refund", [u32(e.id), u32(index), addr(e.client)], $("e-msg"));
        await openEscrow(e.id);
      }));
    }
    if (!e.funded && isClient) {
      actions.appendChild(actionBtn("موّل العقد", "btn small", async () => {
        await send("fund", [u32(e.id), addr(e.client)], $("e-msg"));
        await openEscrow(e.id);
      }));
    }

    row.innerHTML = `
      <div class="left">
        <span class="num">المرحلة ${index + 1}</span>
        <span class="amt">${formatAmount(m.amount, meta)}</span>
      </div>
    `;
    const chip = document.createElement("span");
    chip.className = `status ${st}`;
    chip.textContent = STATUS_AR[st] || st;
    const right = document.createElement("div");
    right.className = "actions";
    right.appendChild(chip);
    right.appendChild(actions);
    row.appendChild(right);
    box.appendChild(row);
  });
}

function actionBtn(label, cls, fn) {
  const b = document.createElement("button");
  b.className = cls;
  b.textContent = label;
  b.addEventListener("click", async (ev) => {
    ev.stopPropagation();
    b.disabled = true;
    try {
      await fn();
    } catch (err) {
      setMsg($("e-msg"), err.message, true);
    } finally {
      b.disabled = false;
    }
  });
  return b;
}

function showTab(name) {
  document.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.tab === name));
  document.querySelectorAll(".panel").forEach((p) => p.classList.add("hidden"));
  const panel = $(`panel-${name}`);
  if (panel) panel.classList.remove("hidden");
}

// ---- forms -----------------------------------------------------------------

$("form-new").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const msg = $("new-msg");
  setMsg(msg, "جارٍ الإنشاء…");
  try {
    if (!state.address) throw new Error("اربط المحفظة أولاً.");
    const amounts = $("f-amounts").value
      .split(",")
      .map((s) => Number(s.trim()))
      .filter((n) => Number.isFinite(n) && n > 0);
    if (!amounts.length) throw new Error("أدخل مبلغاً واحداً على الأقل.");
    const hash = await send(
      "create_escrow",
      [addr(state.address), addr($("f-freelancer").value.trim()), addr($("f-token").value.trim()), i128Vec(amounts)],
      msg,
    );
    setMsg(msg, `أُنشئ العقد. المعاملة ${hash.slice(0, 12)}…`);
    await loadList();
    showTab("list");
  } catch (err) {
    setMsg(msg, err.message, true);
  }
});

$("form-split").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const msg = $("split-msg");
  setMsg(msg, "جارٍ التوزيع…");
  try {
    if (!state.address) throw new Error("اربط المحفظة أولاً.");
    const pairs = $("s-payees").value
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .map((line) => {
        const [address, amount] = line.split(":").map((s) => s.trim());
        return { address, amount: Number(amount) };
      });
    if (!pairs.length) throw new Error("أضف مستفيداً واحداً على الأقل.");
    const hash = await send(
      "split_pay",
      [addr(state.address), addr($("s-token").value.trim()), payeeVec(pairs)],
      msg,
    );
    setMsg(msg, `وُزّعت الدفعة. المعاملة ${hash.slice(0, 12)}…`);
  } catch (err) {
    setMsg(msg, err.message, true);
  }
});

// ---- wiring ----------------------------------------------------------------

document.querySelectorAll(".tab").forEach((t) =>
  t.addEventListener("click", () => {
    if (t.dataset.tab === "list") loadList();
    showTab(t.dataset.tab);
  }),
);
$("connect").addEventListener("click", connect);
$("refresh").addEventListener("click", loadList);
$("back").addEventListener("click", () => {
  showTab("list");
  loadList();
});
$("f-token").value = DEFAULT_TOKEN;
$("s-token").value = DEFAULT_TOKEN;
$("contract-line").textContent = `contract ${CONTRACT_ID} · ${EXPLORER}/contract/${CONTRACT_ID}`;

loadList();
const deepLink = window.location.hash.match(/^#escrow\/(\d+)$/);
if (deepLink) openEscrow(Number(deepLink[1]));
