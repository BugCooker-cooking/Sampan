package shop.core;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.math.BigDecimal;
import org.junit.jupiter.api.Test;

class OrderTest {

    @Test
    void sumsUp() {
        Order order = new Order().add("12.50", 2).add("8.00", 1);
        assertEquals(new BigDecimal("33.00"), order.total());
    }

    @Test
    void knowsWhereItRuns() {
        assertEquals("test", System.getProperty("shop.mode"));
    }

    @Test
    void canBePaid() {
        Order order = new Order();
        order.pay();
        assertTrue(order.isPaid());
    }
}
