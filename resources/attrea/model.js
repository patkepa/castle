// Attrea. Coordinates follow source/attrea.png. The inset leaves room for
// her crown and the tips of the bob to swing inside the square canvas.
function attrea({path, move, turn, scale, num}) {
    const peek = typeof module === 'undefined' ? Peek : require('./peek');
    const hands = typeof module === 'undefined' ? Hands : require('./hands');
    const black = '#060609', white = '#fff', silver = '#b6b8c5', slate = '#656775';
    const ink = d => path(d,black);
    const paper = d => path(d,white);
    const shade = d => path(d,silver);
    const fold = d => path(d,slate);
    const base = scale(.9,.9,627,660);
    const group = (transform,art) => `<g transform="${transform}">${art}</g>`;
    const square = (x,y,w) => ink(`M${x-8} ${y-8}h${w+16}v${w+16}h${-w-16}Z`) +
        paper(`M${x} ${y}h${w}v${w}h${-w}Z`);

    // The scarf folds under the chin. Its outer silver seam keeps the
    // shoulders legible when the portrait sits on a black chat surface.
    const cape = shade('M69 1380L158 1172L226 1133L151 1030Q340 891 590 977Q798 851 1061 959L997 1011Q1094 1099 1136 1209L1011 1188L1154 1380Z') +
        ink('M74 1380L161 1176L236 1135L158 1030Q359 908 570 980Q798 855 1053 959L997 1011Q1100 1106 1128 1200L1001 1184L1147 1380Z') +
        fold('M145 1251L176 1188Q298 1133 454 1123Q261 1188 145 1251M172 1345L502 1145L333 1377H178M832 1202L899 1373H1092L864 1200Z') +
        paper('M491 1360L551 1185L590 1178L593 1217L643 1207L640 1171L698 1158L704 1194L756 1181L752 1142L817 1122L824 1160L878 1146L871 1109L936 1098L948 1137L1003 1129L993 1093Q1016 1092 1038 1097Q1070 1134 1093 1175C980 1145 775 1239 532 1255L514 1360Z');
    const collar = ink('M202 1037Q337 948 464 950L443 908L768 839L729 944C856 870 973 913 1033 963Q833 955 563 1112L275 1113Z') +
        fold('M189 1038Q273 999 326 992L429 1035L397 985Q436 984 522 1033L509 1061Q268 1023 225 1065L249 1118Z M545 1021Q566 911 710 950Q602 979 545 1021M597 1074L779 957Q858 898 1012 962Q840 951 597 1074');
    const brooch = ink('M548 984Q565 1085 671 1101Q569 1122 527 1239Q509 1130 411 1110Q512 1084 548 984') +
        paper('M544 1013L562 1077Q589 1093 632 1102Q583 1117 562 1134L530 1210Q524 1155 513 1134Q485 1119 448 1109Q496 1096 517 1081Z');

    const leftTrail = ink('M388 414C193 429 155 472 115 528Q73 539 11 581Q14 674 67 748L123 674L92 786L3 853L104 870Q132 946 184 988L207 921Q307 996 378 1024Q366 975 391 898L570 889L621 488Z') +
        paper('M342 432Q208 418 115 545L70 567L30 589Q34 649 68 709Q107 642 181 640Q138 704 110 778L188 746L40 844L145 854L263 789L217 907Q289 974 358 999Q354 944 370 907L328 870Q444 935 548 955L556 875Z') +
        shade('M163 721Q192 608 321 501Q291 552 296 639L316 649Q217 685 163 721M126 862L263 789Q202 857 176 952Q141 907 126 862M301 833Q355 890 441 924L369 907L330 871L370 907Q354 944 358 999L329 986Q304 897 301 833');
    const rightTrail = ink('M846 337L1091 472L1126 537Q1246 596 1246 686L1221 840L1187 774L1080 907L1045 906L1028 865L993 932L954 900L713 1000L746 896L636 952L622 468Z') +
        paper('M872 370L1080 493L1148 586Q1199 610 1225 681Q1228 717 1216 790Q1200 734 1181 709Q1185 751 1177 771L1089 877L1088 852L1029 817Q1029 837 1016 850Q1006 770 965 703Q1001 837 985 898Q965 882 952 878L917 898L812 933L738 971L777 885L815 853Q753 883 697 891Z') +
        shade('M738 971L778 885L815 853L696 891L862 786L822 923L785 939ZM931 658Q936 772 889 865Q954 811 982 769L966 704ZM1101 698Q1142 758 1089 877L1177 771ZM650 943L757 889L740 929Z');
    const silhouette = ink('M312 566Q337 248 638 270C837 263 926 457 856 685Q848 778 708 891L594 956L551 968L474 936Q381 894 354 795L370 855Q294 738 312 566Z') +
        paper('M353 795Q418 895 544 947L548 979L535 985L531 959Q391 911 362 848L371 855Z');
    const crown = ink('M72 441Q151 239 353 99Q323 203 315 274Q451 161 554 123L666 180Q699 170 742 172L672 95Q789 90 859 145Q867 78 829 0C933 35 1030 146 1057 245L1024 276Q1076 291 1123 333L1115 368Q1164 344 1199 306Q1213 428 1102 560L980 536L883 562L856 581Q768 542 677 395L635 511L422 551L351 641L290 589L210 460L178 550L194 437Q128 421 72 441Z') +
        paper('M94 418Q163 251 326 140Q281 242 274 351L498 281L311 320L312 293Q469 173 554 147Q652 198 745 246Q724 218 682 194Q736 184 786 197Q750 143 719 115Q821 119 877 187Q892 102 862 32Q996 116 1037 239L968 283Q1039 271 1103 339Q1096 371 1055 418Q1141 388 1184 346Q1186 437 1106 528L1040 504L1129 572L1050 648L893 564L856 551Q854 518 848 497L838 554Q731 455 681 361Q645 431 638 462L636 422L588 466L556 472L397 523Q493 373 607 254Q412 400 343 552L473 517Q460 538 410 574L337 644Q338 605 359 559L306 640L181 555L184 540L383 393L206 498Q205 455 219 424Q147 407 94 418') +
        shade('M94 418Q111 376 138 331L151 328L135 378L194 370L186 404L238 387L219 424Q147 407 94 418M311 320L312 293L380 246Q479 201 554 201Q449 243 326 317ZM944 280Q981 226 994 151Q1024 197 1037 239L968 283ZM1041 504L1136 467L1106 528Z');
    const fringe = ink('M561 462L673 380L647 447L543 622L627 589L511 834L544 669L493 688Q496 599 561 462Z') +
        paper('M572 422L689 333L637 423L544 635L616 606L521 805L556 655L503 674Q505 589 573 440');
    const pin = ink('M807 479L799 376L782 376L776 333L796 329L799 349L812 346L809 327L829 324L832 343L845 340L842 322L859 319L864 360L853 365L856 390L878 376L871 308L858 307L852 267L874 262L877 282L892 280L889 259L912 254L915 274L930 271L927 250L947 246L955 292L940 298L949 367L977 378L976 353L961 351L957 313L977 310L979 329L992 328L989 308L1010 306L1012 326L1025 325L1022 305L1041 303L1045 348L1029 355L1037 448Z') +
        paper('M894 458L892 426C890 381 945 371 951 426L955 451Z');
    const key = `<path d="M985 447Q977 484 997 481Q1016 479 1007 444M1002 474C966 465 958 526 994 524C1024 525 1017 475 1002 474M997 551L991 523C989 511 1003 511 1005 522L1013 549" fill="none" stroke="${black}" stroke-width="13"/>` +
        ink('M1004 631C953 653 934 586 975 574C969 541 1022 522 1036 563C1077 555 1083 627 1032 625L1041 661L1070 653L1074 670L1048 678L1050 687L1074 681L1078 700L1052 707L1055 720L1026 728Z') +
        paper('M1007 589C984 569 999 552 1011 557C1023 559 1023 571 1017 585C1049 563 1062 605 1032 608Q1020 610 1012 600Q1002 625 982 613C970 601 980 583 1007 589Z');


    const drawArm=hands.artwork({move,turn,scale,path},key);

    // The white lash is independent of the aperture. Keep the star pupils
    // full height behind their own masks, even during a half blink.
    const sockets = [
        {
            name:'Far', x:456, y:714, pupil:464, pivot:520, dir:-1,
            eye:'M371 680Q450 657 509 687Q539 700 527 754Q518 820 451 808Q380 797 371 680Z',
            wing:'M242 616Q310 636 375 626Q470 618 536 690Q464 653 361 679Q363 732 411 787L344 741L255 711L296 687Z',
            lash:'M258 626Q307 640 374 632Q473 625 534 695Q466 643 350 674Q359 736 398 776L351 733L274 710L323 690Z',
            shut:'M535 735Q442 766 357 700L295 687L324 719L306 729L355 736Q458 787 535 735Z',
            brow:'M409 584C458 585 472 597 502 596Q501 618 495 616Z',
            iris:'M-24-87Q-41 13 10 80Q34 34 19-87Z'
        },
        {
            name:'Near', x:707, y:684, pupil:714, pivot:610, dir:1,
            eye:'M602 698C637 655 723 618 802 621C807 700 770 791 695 789C641 789 600 745 602 698Z',
            wing:'M578 711C636 581 710 598 939 530L866 630L904 666L845 682L781 747Q805 678 813 615Q705 608 578 711Z',
            lash:'M595 691C640 596 725 590 922 542L838 639Q862 644 884 660L818 684L788 729Q817 658 819 611C726 606 643 648 595 691Z',
            shut:'M598 713Q702 748 817 652L877 634L850 674L872 680L820 694Q701 767 598 713Z',
            brow:'M591 562C622 515 674 482 738 484L744 488Q653 516 602 574Q591 568 591 562Z',
            iris:'M-27-105C-37-35-27 53 6 90Q36 22 17-97Z'
        }
    ];
    const star = paper('M-3-26Q0-5 15 0Q1 3 0 25Q-4 5-18 2Q-4 0-3-26Z');
    function eye(add,p,face,s) {
        const {name,x,y,dir,pupil,pivot} = s;
        const wink = dir === 1 ? p.wink : 0;
        const shut = Math.max(p.blink,wink);
        const arch = p.angry * -14 + 10*p.sad + 3*p.smile;
        const socket = face + scale(1-dir*p.yaw*.052,1,pivot,y);
        const frame = socket + move(0,20*p.angry - 8*p.alert + 7*p.smile)
            + turn(dir*arch,x,y);
        const aperture = num((1-shut)*(1-.32*p.angry+.15*p.alert-.1*p.smile));
        const compress = scale(1,Math.max(.001,aperture),x,y+21);
        const irisScale = 1 - .22*p.alert - .13*p.angry + .045*p.smile;
        const iris = move(pupil+(dir===1 ? 38:24)*p.gazeX, y+22*p.gazeY+12*p.angry)
            + scale(irisScale,irisScale,0,0);
        const opacity = aperture < .09 ? 0 : 1;
        const fade = (art,value) => `<g opacity="${value}">${art}</g>`;
        add(name+'-sclera',frame+compress,fade(paper(s.eye),opacity));
        const uncompress = scale(1,1/Math.max(.001,aperture),x,y+21);
        add(name+'-iris',frame+compress,group(uncompress+iris,fade(ink(s.iris)+star,opacity)),s.eye);
        const closed = wink > .7 ? scale(1,-1,x,y+14) + turn(-8,x,y+14) : '';
        const outline = group(compress,ink(s.wing)+paper(s.lash));
        const stroke = group(closed,`<path d="${s.shut}" stroke="${black}" stroke-width="14"/>` + paper(s.shut));
        add(name+'-lash',frame,fade(outline,opacity)+fade(stroke,num(1-opacity)));
        const brow = (dir===1 ? 1 : .55)*p.brow + p.alert + .35*p.smile - p.angry;
        add(name+'-brow',socket + move(0,-29*brow+18*p.angry)
            + turn(dir*(arch*1.35 - p.angry*4 + p.sad*17),x,y-118),paper(s.brow));
    }
    function mouth(add,p,face) {
        const {smile,angry,sad,round,open} = p;
        const frame = face + move(611+p.yaw*7,848-5*smile-7*angry+5*open)
            + turn(9*angry+6*sad-4*smile,0,0);
        const width = num(43+37*smile+21*open-29*round-10*sad);
        const arch = num(2+27*smile-37*sad-33*angry);
        const tip = num(-27+20*angry+23*sad-9*smile+14*round);
        const lip = num(10-8*round);
        const gap = num(57*open);
        const arc = `M${-width} ${lip}Q0 ${num(arch-gap*.56)} ${width} ${tip}
            C${width-8+12*open} ${tip+27+gap} ${-width*.12} ${19+arch+gap} ${num(-width+10)} ${lip+11}Z`;
        add('Mouth',frame,paper(arc));
    }

    function draw(add,p) {
        const {yaw,pitch,roll,sway,breath,lean,swing,bounce,sad,angry} = p;
        const gravity=peek.gravity(p.angle);
        const chest = base + turn(gravity.shoulder,627,660) + move(6*sway+9*yaw,-11*breath+9*sad-7*angry)
            + turn(.22*roll,615,1240);
        const head = base + move(7*sway+17*yaw,18*pitch-10*breath+14*sad)
            + turn(roll*.82,606,820) + scale(1+.033*lean,1+.033*lean,625,675);
        const face = head + move(26*yaw,18*pitch);
        const hair = head + move(10*yaw,7*pitch);
        const lag = -.66*swing+1.4*sway;
        add('Cape',chest,cape);
        add('Collar',chest+move(4*yaw,-2*breath),collar);
        add('Neck',chest,ink('M462 834L544 1062L787 826Z'));
        add('Left-trail',head+turn(lag+.36*bounce+gravity.bob+gravity.spread,424,428),leftTrail);
        add('Right-trail',head+turn(lag-.54*bounce+gravity.bob-gravity.spread,810,443),rightTrail);
        add('Head',head+move(9*yaw,6*pitch),silhouette);
        add('Crown',hair+turn(.17*bounce,627,545),crown);
        for (const socket of sockets) eye(add,p,face,socket);
        add('Freckles',face,paper('M724 799H740V815H724Z M747 783H765V801H747Z'));
        mouth(add,p,face);
        add('Fringe',hair+turn(.67*lag-.24*bounce+.64*gravity.bob+.75*gravity.spread,624,407),fringe);
        add('Keep',hair,pin);
        add('Key',hair+turn(gravity.key-.75*roll-1.6*swing+3*sway,997,455),p.keyOff ? '' : key);
        add('North-pixels',hair+move(-6*sway,5*breath),square(327,103,37));
        add('West-pixels',head+move(7*sway,9*breath),square(80,508,37)+square(121,478,26));
        add('East-pixels',head+move(-8*sway,-9*breath),
            square(1126,534,51)+square(1178,498,25)+square(1047,867,27));
        add('Star',chest+turn(.38*lag,540,1109),brooch);
        drawArm(add,p);
    }
    return {
        title:'Attrea', draw, sockets, star, viewBox:[0,0,1254,1254], sheetBox:[0,0,1254,1254],
        avatarBox:[165,225,918,918],
        variants:[
            ['Open',{open:1},['Mouth']], ['Round',{open:.8,round:1},['Mouth']],
            ['Closed',{blink:1},['Near-lash','Far-lash']],
            ['Hand',{handSheet:true},hands.names]
        ]
    };
}
if (typeof module !== 'undefined') module.exports = attrea;
