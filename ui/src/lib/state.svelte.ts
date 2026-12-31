// The one thing the browser keeps: the theme.

export const theme = $state({ dark: localStorage.getItem('theme') !== 'light' });

export function toggleTheme() {
  theme.dark = !theme.dark;
  localStorage.setItem('theme', theme.dark ? 'dark' : 'light');
}
