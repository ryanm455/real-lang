#include <iostream>

#include <vector>

extern void printf();

int val() {
	return 3;
}

int two = val();
int add(int one, int two) {
	return one + two;
}

int hello(int hi) {
	auto t = "Hello";
	std::vector<int> test = {23, 43};
	auto o = add(test[0], test[1]);
	return add(o, hi);
}

int main() {
	while (true) {
		4 * 2;
		break;
	}
	std::cout << two << std::endl;
	two = 2;
	std::cout << two << std::endl;
	for (auto i = 0; i < 10; i = i + 1) {
		std::cout << "Hello" << i << std::endl;
	}
	return 0;
}

