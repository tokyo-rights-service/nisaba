// Without scripts each example has its own heading and screenshot.
const examples = [...document.querySelectorAll(".example")];
const picker = document.querySelector(".picker");

function select(active) {
  examples.forEach((section, i) => {
    section.hidden = i !== active;
    picker.children[i].setAttribute("aria-pressed", i === active);
  });
}

examples.forEach((section, i) => {
  const button = document.createElement("button");
  button.textContent = section.dataset.format;
  button.setAttribute("aria-controls", section.id);
  button.addEventListener("click", () => select(i));
  picker.append(button);
});
select(0);
