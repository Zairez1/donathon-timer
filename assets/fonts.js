// Шрифты Google Fonts (все с кириллицей или хотя бы с цифрами) и доступные начертания
window.DT_FONTS = {
  "Rubik": "400;500;700;800;900",
  "Montserrat": "400;500;700;800;900",
  "Unbounded": "400;500;700;800;900",
  "Exo 2": "400;500;700;800;900",
  "Tektur": "400;500;700;800;900",
  "Oswald": "400;500;700",
  "Russo One": "400",
  "Dela Gothic One": "400",
  "Rubik Mono One": "400",
  "Press Start 2P": "400",
  "JetBrains Mono": "400;500;700;800",
  "Roboto Mono": "400;500;700",
  "Comfortaa": "400;500;700",
  "Play": "400;700",
  "Lobster": "400",
  "Orbitron": "400;500;700;800;900",
  "Bebas Neue": "400",
  "Bungee": "400",
};
window.dtFontUrl = name => window.DT_FONTS[name]
  ? `https://fonts.googleapis.com/css2?family=${encodeURIComponent(name).replace(/%20/g, '+')}:wght@${window.DT_FONTS[name]}&display=swap`
  : null;
