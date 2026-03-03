<template>
  <div class="loading-state">
    <div class="logo-wrapper">
      <svg class="loading-logo" xmlns="http://www.w3.org/2000/svg" viewBox="80 50 352 420">
        <defs>
          <radialGradient id="ls-glow" cx="256" cy="260" r="128" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stop-color="#9e9e9e" stop-opacity="0.18"/>
            <stop offset="100%" stop-color="#9e9e9e" stop-opacity="0"/>
          </radialGradient>
          <radialGradient id="ls-body" cx="256" cy="260" r="75" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stop-color="#bdbdbd"/>
            <stop offset="50%" stop-color="#9e9e9e"/>
            <stop offset="100%" stop-color="#757575"/>
          </radialGradient>
          <radialGradient id="ls-hl" cx="256" cy="234" r="48" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stop-color="#ffffff" stop-opacity="0.35"/>
            <stop offset="100%" stop-color="#ffffff" stop-opacity="0"/>
          </radialGradient>
        </defs>

        <circle cx="256" cy="260" r="128" fill="url(#ls-glow)"/>

        <!-- Legs -->
        <g class="legs" fill="#bdbdbd" opacity="0.55">
          <path d="M218,194 Q88,42 54,50 Q105,76 260,232Z"/>
          <path d="M294,194 Q424,42 458,50 Q407,76 252,232Z"/>
          <path d="M212,224 Q48,112 28,96 Q64,136 244,252Z"/>
          <path d="M300,224 Q464,112 484,96 Q448,136 268,252Z"/>
          <path d="M212,288 Q48,400 28,418 Q64,378 244,266Z"/>
          <path d="M300,288 Q464,400 484,418 Q448,378 268,266Z"/>
          <path d="M218,316 Q88,464 54,458 Q105,440 260,282Z"/>
          <path d="M294,316 Q424,464 458,458 Q407,440 252,282Z"/>
        </g>

        <!-- Body -->
        <ellipse cx="256" cy="296" rx="34" ry="46" fill="url(#ls-body)"/>
        <ellipse cx="256" cy="264" rx="20" ry="8" fill="#616161" opacity="0.12"/>
        <ellipse cx="256" cy="232" rx="40" ry="42" fill="url(#ls-body)"/>
        <circle cx="256" cy="236" r="48" fill="url(#ls-hl)"/>

        <!-- Eyes -->
        <circle cx="244" cy="224" r="5.5" fill="#e0e0e0" opacity="0.7"/>
        <circle cx="268" cy="224" r="5.5" fill="#e0e0e0" opacity="0.7"/>
      </svg>
    </div>
    <div v-if="message" class="loading-message">{{ message }}</div>
  </div>
</template>

<script setup lang="ts">
withDefaults(defineProps<{
  skeleton?: boolean;
  skeletonCount?: number;
  skeletonHeight?: string;
  message?: string;
}>(), {
  skeleton: false,
  skeletonCount: 5,
  skeletonHeight: '60px',
});
</script>

<style scoped>
.loading-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: 48px 24px;
  min-height: 260px;
  user-select: none;
}

.logo-wrapper {
  width: 96px;
  height: 96px;
  animation: logo-breathe 2s ease-in-out infinite;
}

.loading-logo {
  width: 100%;
  height: 100%;
  filter: drop-shadow(0 0 12px rgba(158, 158, 158, 0.2));
}

.loading-logo .legs {
  animation: legs-shimmer 2s ease-in-out infinite;
}

.loading-message {
  margin-top: 16px;
  font-size: 13px;
  color: #9e9e9e;
  letter-spacing: 0.5px;
}

@keyframes logo-breathe {
  0%, 100% {
    transform: scale(1);
    opacity: 0.55;
  }
  50% {
    transform: scale(1.08);
    opacity: 1;
  }
}

@keyframes legs-shimmer {
  0%, 100% {
    opacity: 0.35;
  }
  50% {
    opacity: 0.65;
  }
}
</style>
