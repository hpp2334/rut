import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import './app.css';

const root = document.getElementById('app');
if (root === null) {
    throw new Error('missing #app root');
}
createRoot(root).render(
    <StrictMode>
        <App />
    </StrictMode>,
);
