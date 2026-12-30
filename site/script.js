(function () {
  'use strict';

  /* ========== Elements ========== */
  var nav = document.getElementById('nav');
  var burger = document.getElementById('burger');
  var navLinks = document.querySelector('.nav-links');
  var scrollProgress = document.getElementById('scrollProgress');
  var backTop = document.getElementById('backTop');

  /* ========== Scroll: Nav + Progress + BackTop + NavHighlight ========== */
  var sections = document.querySelectorAll('section[id]');
  var navAnchors = navLinks.querySelectorAll('a[data-target]');

  function onScroll() {
    var sy = window.scrollY;
    var docH = document.documentElement.scrollHeight - window.innerHeight;
    var pct = docH > 0 ? (sy / docH) * 100 : 0;

    if (sy > 20) nav.classList.add('scrolled');
    else nav.classList.remove('scrolled');

    scrollProgress.style.width = pct + '%';

    if (sy > 600) backTop.classList.add('show');
    else backTop.classList.remove('show');

    var current = '';
    for (var i = 0; i < sections.length; i++) {
      var top = sections[i].getBoundingClientRect().top;
      if (top < 120) current = sections[i].id;
    }
    navAnchors.forEach(function (a) {
      if (a.dataset.target === current) a.classList.add('active');
      else a.classList.remove('active');
    });
  }
  window.addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  /* ========== Burger Menu ========== */
  burger.addEventListener('click', function () {
    navLinks.classList.toggle('open');
    burger.classList.toggle('open');
  });
  navAnchors.forEach(function (link) {
    link.addEventListener('click', function () {
      navLinks.classList.remove('open');
      burger.classList.remove('open');
    });
  });

  /* ========== Back to Top ========== */
  backTop.addEventListener('click', function () {
    window.scrollTo({ top: 0, behavior: 'smooth' });
  });

  /* ========== Reveal on Scroll (with stagger) ========== */
  var reveals = document.querySelectorAll('.reveal');
  reveals.forEach(function (el, i) {
    var siblings = el.parentElement ? el.parentElement.children : [];
    var idx = 0;
    for (var j = 0; j < siblings.length; j++) {
      if (siblings[j] === el) { idx = j; break; }
    }
    if (idx > 0 && idx <= 3) el.classList.add('reveal-delay-' + idx);
  });
  var observer = new IntersectionObserver(
    function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          entry.target.classList.add('reveal-in');
          observer.unobserve(entry.target);
        }
      });
    },
    { threshold: 0.1, rootMargin: '0px 0px -60px 0px' }
  );
  reveals.forEach(function (el) { observer.observe(el); });

  /* ========== Animated Stats ========== */
  var statNums = document.querySelectorAll('.stat-num');
  var statObserver = new IntersectionObserver(
    function (entries) {
      entries.forEach(function (entry) {
        if (!entry.isIntersecting) return;
        var el = entry.target;
        var target = parseInt(el.dataset.target, 10);
        var suffix = el.dataset.suffix || '';
        var duration = 1600;
        var start = performance.now();
        function tick(now) {
          var p = Math.min((now - start) / duration, 1);
          var eased = 1 - Math.pow(1 - p, 3);
          var val = Math.floor(target * eased);
          el.textContent = val.toLocaleString() + suffix;
          if (p < 1) requestAnimationFrame(tick);
        }
        requestAnimationFrame(tick);
        statObserver.unobserve(el);
      });
    },
    { threshold: 0.5 }
  );
  statNums.forEach(function (el) { statObserver.observe(el); });

  /* ========== Particle Background ========== */
  var canvas = document.getElementById('particles');
  if (!canvas) return;
  var ctx = canvas.getContext('2d');
  var particles = [];
  var PARTICLE_COUNT = 90;
  var colors = ['#6366f1', '#8b5cf6', '#ec4899', '#06b6d4'];

  function resizeCanvas() {
    canvas.width = canvas.offsetWidth;
    canvas.height = canvas.offsetHeight;
  }
  resizeCanvas();
  window.addEventListener('resize', resizeCanvas);

  for (var i = 0; i < PARTICLE_COUNT; i++) {
    particles.push({
      x: Math.random() * canvas.width,
      y: Math.random() * canvas.height,
      vx: (Math.random() - 0.5) * 0.4,
      vy: (Math.random() - 0.5) * 0.4,
      r: Math.random() * 2 + 0.8,
      color: colors[Math.floor(Math.random() * colors.length)],
      alpha: Math.random() * 0.5 + 0.15
    });
  }

  function animateParticles() {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    for (var i = 0; i < particles.length; i++) {
      var p = particles[i];
      p.x += p.vx; p.y += p.vy;
      if (p.x < 0 || p.x > canvas.width) p.vx *= -1;
      if (p.y < 0 || p.y > canvas.height) p.vy *= -1;
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2);
      ctx.fillStyle = p.color;
      ctx.globalAlpha = p.alpha;
      ctx.fill();
    }
    for (var a = 0; a < particles.length; a++) {
      for (var b = a + 1; b < particles.length; b++) {
        var dx = particles[a].x - particles[b].x;
        var dy = particles[a].y - particles[b].y;
        var dist = Math.sqrt(dx * dx + dy * dy);
        if (dist < 120) {
          ctx.beginPath();
          ctx.moveTo(particles[a].x, particles[a].y);
          ctx.lineTo(particles[b].x, particles[b].y);
          ctx.strokeStyle = particles[a].color;
          ctx.globalAlpha = (1 - dist / 120) * 0.12;
          ctx.lineWidth = 1;
          ctx.stroke();
        }
      }
    }
    ctx.globalAlpha = 1;
    requestAnimationFrame(animateParticles);
  }
  animateParticles();

  /* ========== Smooth Anchor Offset ========== */
  document.querySelectorAll('a[href^="#"]').forEach(function (link) {
    link.addEventListener('click', function (e) {
      var href = this.getAttribute('href');
      if (href === '#') return;
      var target = document.querySelector(href);
      if (!target) return;
      e.preventDefault();
      var pos = target.getBoundingClientRect().top + window.scrollY - 72;
      window.scrollTo({ top: pos, behavior: 'smooth' });
    });
  });
})();
