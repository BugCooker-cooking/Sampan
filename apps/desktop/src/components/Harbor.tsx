// Loaded only on the welcome screen. All scenery is static.
import "./harbor.css";

export default function Harbor() {
  return (
    <svg className="harbor-art" aria-hidden="true" viewBox="0 0 1000 338" preserveAspectRatio="xMidYMid slice">
      <defs>
        <linearGradient id="bay-sky" x2="0" y2="1">
          <stop stopColor="var(--sky)" /><stop offset=".78" stopColor="var(--mist)" /><stop offset="1" stopColor="var(--glow)" />
        </linearGradient>
        <radialGradient id="bay-mist">
          <stop stopColor="var(--glow)" /><stop offset=".4" stopColor="var(--haze)" stopOpacity=".75" />
          <stop offset="1" stopColor="var(--haze)" stopOpacity="0" />
        </radialGradient>
        <linearGradient id="bay-sun" x2="0" y2="1">
          <stop stopColor="#fff5be" /><stop offset=".6" stopColor="#ffc16a" /><stop offset="1" stopColor="#ff8155" />
        </linearGradient>
        <linearGradient id="bay-bay" x2="0" y2="1">
          <stop stopColor="var(--shore)" /><stop offset=".58" stopColor="var(--sea)" /><stop offset="1" stopColor="var(--channel)" />
        </linearGradient>
        <linearGradient id="bay-light" x2="0" y2="1">
          <stop stopColor="#fff3c8" /><stop offset="1" stopColor="#ffa84a" stopOpacity=".25" />
        </linearGradient>
        <linearGradient id="bay-paper" x1=".8" y1=".4" x2=".7" y2="1">
          <stop stopColor="#fff" /><stop offset="1" stopColor="#b0edff" />
        </linearGradient>
        <linearGradient id="bay-fold" x2=".5" y2="1">
          <stop stopColor="#a5ffff" /><stop offset=".55" stopColor="#10c9ef" /><stop offset="1" stopColor="#0878ce" />
        </linearGradient>
        <path id="bay-fir" d="M0 0l4-6h-2l4-7h-2l3-6h-1L9-29l3 10h-1l3 6h-2l4 7h-2l4 6z" />
        <g id="bay-grove">
          <use href="#bay-fir" transform="scale(.72)" /><use href="#bay-fir" x="9" />
          <use href="#bay-fir" transform="translate(18) scale(.55)" /><use href="#bay-fir" transform="translate(26) scale(1.35)" />
          <use href="#bay-fir" transform="translate(42) scale(.85)" /><use href="#bay-fir" x="51" />
          <use href="#bay-fir" transform="translate(61) scale(.63)" />
        </g>
        <path id="bay-gull" d="M0 0Q10-1 15 6Q22-2 32 0Q22 1 15 10Q10 3 0 0Z" />
      </defs>

      <path fill="url(#bay-sky)" d="M0 0h1000v204H0z" />
      <ellipse fill="url(#bay-mist)" cx="365" cy="140" rx="354" ry="175" />
      <circle cx="366" cy="121" r="63" fill="url(#bay-sun)" />
      <g fill="var(--cloud)" opacity=".55">
        <path d="M0 59Q66 55 88 62L228 69H0ZM54 83L202 81 309 86H115ZM387 142L472 138 520 142ZM724 64L834 58 1000 67ZM843 89L968 83 1000 86V89Z" />
        <path d="M240 116L307 112 369 116ZM114 122L203 120 280 122ZM483 39L537 37 595 39Z" />
      </g>
      <g fill="var(--birds)">
        <use href="#bay-gull" transform="translate(467 81) rotate(-15) scale(1.05)" />
        <use href="#bay-gull" transform="translate(509 55) rotate(12) scale(.7)" />
        <use href="#bay-gull" transform="translate(531 79) rotate(7) scale(.49)" />
      </g>

      <path fill="var(--far)" d="M0 85L106 127 183 101 223 108 268 136 287 140 321 161 376 168 425 151 457 152 494 130 520 133 567 101 602 112 646 131 714 87 758 91 804 119 900 107 1000 112V202H0Z" />
      <path fill="var(--ridge)" d="M0 68L39 76 92 108 141 121 165 119 203 137 221 138 252 154 268 154 322 177 393 183 449 176 556 131 589 134 655 104 699 126 721 129 763 146 889 83 930 90 967 80 1000 69V202H0Z" />
      <path fill="var(--cape)" d="M0 115L44 121 109 158 170 152 204 166 290 179 328 191 434 193 503 181 551 182 598 159 656 156 696 145 760 157 811 139 873 138 915 114 955 99 1000 104V203H0Z" />
      <path fill="var(--mist)" opacity=".35" d="M0 158L318 186 488 190 805 175 1000 165V203H0Z" />
      <path fill="var(--forest)" d="M0 111L33 120 78 148 142 164 169 182 247 191 269 201H0ZM700 199L750 187 817 182 838 171 921 156 964 134 1000 129V203H700Z" />
      <g fill="var(--forest)">
        <use href="#bay-grove" transform="translate(0 129) scale(.95)" /><use href="#bay-grove" transform="translate(51 154) scale(.8)" />
        <use href="#bay-grove" transform="translate(102 166) scale(.55)" /><use href="#bay-grove" transform="translate(130 179) scale(.46)" />
        <use href="#bay-grove" transform="translate(875 167) scale(.87)" /><use href="#bay-grove" transform="translate(931 147) scale(1.2)" />
      </g>
      <path fill="url(#bay-bay)" d="M0 200h1000v138H0z" />
      <path fill="url(#bay-mist)" opacity=".85" d="M68 190H671V233H68Z" />
      <path fill="url(#bay-light)" d="M309 199H425L405 204H458L387 209 420 212 355 215H429L407 219 434 220 363 223 384 225 347 228H412L398 231 451 233 396 236 387 241 324 243H420L414 247 310 248 342 244 319 240 357 236 293 234 335 229 313 226 347 224 299 221 339 218 305 213 333 209 283 206 338 204Z" />
      <path fill="#ffe399" opacity=".8" d="M289 255L378 252 416 255ZM392 264H451L380 267ZM313 276L363 273 391 276ZM293 279H319V281H293ZM352 293H399L381 296ZM349 310L386 309 366 311Z" />
      <g fill="var(--channel)" opacity=".58">
        <path d="M0 201L259 202 186 208 225 214 57 216 132 220 34 224 99 228 0 239ZM770 200H1000V231L904 228 948 224 798 221 892 214 744 211 868 207Z" />
        <path d="M33 250L174 247 224 250ZM81 283L249 279 291 283ZM33 309L158 300 195 301ZM462 278L547 273 649 274 604 281 507 282 524 279ZM563 287H627L612 291 479 294ZM536 301L610 297 588 302ZM876 246L1000 242V247ZM727 314L846 306 941 309Z" />
      </g>
      <g fill="#e2ffff" opacity=".6">
        <path d="M95 229L241 225 280 227ZM246 239H285L235 241ZM438 218L545 216 526 219ZM711 230L825 227 846 230ZM685 245H789L703 248ZM824 264L973 261 931 265ZM469 306L488 304H524ZM100 320L289 316 251 320ZM717 292L785 290 824 292Z" />
      </g>
      <g fill="var(--pine)">
        <path d="M0 143L64 172 104 178 131 196 178 202 186 208H0ZM745 207L778 190 832 183 871 178 905 183 937 166 1000 153V207Z" />
        <use href="#bay-grove" transform="translate(-41 166) scale(1.56)" /><use href="#bay-grove" transform="translate(38 185) scale(1.12)" />
        <use href="#bay-grove" transform="translate(88 198) scale(.7)" /><use href="#bay-grove" transform="translate(940 172) scale(1.75)" />
        <use href="#bay-grove" transform="translate(881 187) scale(.92)" /><use href="#bay-grove" transform="translate(797 191) scale(.44)" />
      </g>
      <g transform="translate(856 182)">
        <path fill="#fff6dc" d="M-9-49H9L15 0H-15Z" />
        <path fill="#9eb9dd" d="M3-49H9L15 0H4Z" />
        <path fill="#ef6f42" d="M-10-36H10L12-25H-12ZM-13-63L0-73 13-63ZM-27-12L-16-20-4-12Z" />
        <path fill="#ffeb91" d="M-9-62H9V-50H-9Z" />
        <path fill="var(--pine)" d="M-13-52H13V-47H-13ZM-11-64H11V-61H-11ZM-2-18H2V-11H-2Z" />
        <path fill="#ffedc4" d="M-25-12H-7V0H-25Z" />
        <path stroke="var(--pine)" strokeWidth="2" d="M-8-62V-51M0-62V-51M8-62V-51M0-70V-79" />
      </g>

      <path fill="#063773" opacity=".5" d="M424 271L602 262 686 268 614 276H486Z" />
      <path fill="url(#bay-fold)" d="M585 91L629 196 555 216Z" />
      <path fill="url(#bay-paper)" d="M585 91L558 216 473 204Z" />
      <path fill="#fff" d="M585 91L481 205 473 204Z" />
      <path fill="#0657aa" d="M417 206L555 217 681 184 562 249Z" />
      <path fill="url(#bay-fold)" d="M417 206L556 238 499 275Z" />
      <path fill="#baffff" d="M417 206L556 238 552 241Z" />
      <path fill="url(#bay-paper)" d="M681 184L611 265 499 275 546 232Z" />
      <path fill="#fff" d="M681 184L549 237 499 275 546 232Z" />
      <path fill="#d2ffff" d="M621 258L601 269 685 264 604 272 426 277 558 267 491 268 328 270 478 264 472 257 490 263 600 261ZM664 278H762L661 281ZM434 284H525L459 287ZM623 299H680L651 302Z" />
      <path fill="var(--pine)" d="M0 280L34 287 69 312 100 318 116 338H0ZM898 338L913 321 936 321 969 299 1000 295V338Z" />
    </svg>
  );
}
